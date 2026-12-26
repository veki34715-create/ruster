use super::vdf::{self, Value};
use super::{executable, path_key, ScanChunk, ScanEnv};
use crate::model::{game_id, launch_kind_for_executable, Game, LaunchKind, LibraryRoot, Store};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const SKIP_APPIDS: &[&str] = &["228980"];

pub fn scan(env: &ScanEnv) -> ScanChunk {
    let mut chunk = ScanChunk::default();
    let mut libraries: Vec<PathBuf> = Vec::new();
    let mut seen_libraries: HashSet<String> = HashSet::new();
    let mut seen_roots: HashSet<String> = HashSet::new();

    for root in candidate_roots(env) {
        if !root.is_dir() || !seen_roots.insert(path_key(&root)) {
            continue;
        }
        add_library(&root, &mut libraries, &mut seen_libraries);
        if let Some(file) = find_library_folders_file(&root) {
            match fs::read_to_string(&file) {
                Ok(text) => match vdf::parse(&text) {
                    Ok(doc) => {
                        for path in library_folder_paths(&doc) {
                            if path.is_dir() {
                                add_library(&path, &mut libraries, &mut seen_libraries);
                            }
                        }
                    }
                    Err(err) => chunk.warnings.push(format!(
                        "Could not read Steam library list {}: {err}",
                        file.display()
                    )),
                },
                Err(err) => chunk.warnings.push(format!(
                    "Could not open Steam library list {}: {err}",
                    file.display()
                )),
            }
        }
    }

    let mut seen_appids: HashSet<String> = HashSet::new();
    for library in libraries {
        let Some(steamapps) = find_steamapps_dir(&library) else {
            continue;
        };
        let mut games_here = 0usize;
        let mut manifests: Vec<PathBuf> = match fs::read_dir(&steamapps) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| is_appmanifest(path))
                .collect(),
            Err(err) => {
                chunk.warnings.push(format!(
                    "Could not open Steam library {}: {err}",
                    library.display()
                ));
                continue;
            }
        };
        manifests.sort();
        for manifest in manifests {
            match parse_manifest(&manifest, &steamapps) {
                Ok(Some(game)) => {
                    if let Some(app_id) = &game.app_id {
                        if !seen_appids.insert(app_id.clone()) {
                            continue;
                        }
                    }
                    chunk.games.push(game);
                    games_here += 1;
                }
                Ok(None) => {}
                Err(err) => chunk.warnings.push(format!(
                    "Skipped Steam manifest {}: {err}",
                    manifest
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| manifest.display().to_string())
                )),
            }
        }
        if games_here > 0 {
            chunk.roots.push(LibraryRoot {
                store: Store::Steam,
                path: library,
                game_count: games_here,
                source: "Steam library".to_string(),
            });
        }
    }

    chunk
}

fn candidate_roots(env: &ScanEnv) -> Vec<PathBuf> {
    let mut roots = env.steam_roots.clone();
    if let Some(data) = &env.xdg_data_home {
        roots.push(data.join("Steam"));
        roots.push(data.join("steam"));
    }
    if let Some(home) = &env.home {
        roots.push(home.join(".steam/steam"));
        roots.push(home.join(".steam/root"));
        roots.push(home.join(".local/share/Steam"));
        roots.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        roots.push(home.join("snap/steam/common/.local/share/Steam"));
        roots.push(home.join("Library/Application Support/Steam"));
        roots.push(home.join(".local/share/Steam/steamapps"));
    }
    if let Some(program_files) = &env.program_files_x86 {
        roots.push(program_files.join("Steam"));
        roots.push(program_files.join("Valve/Steam"));
    }
    if let Some(local) = &env.local_appdata {
        roots.push(local.join("Steam"));
    }
    roots
}

fn add_library(path: &Path, libraries: &mut Vec<PathBuf>, seen: &mut HashSet<String>) {
    let key = path_key(path);
    if seen.insert(key) {
        libraries.push(path.to_path_buf());
    }
}

fn find_library_folders_file(root: &Path) -> Option<PathBuf> {
    let direct = [
        root.join("steamapps/libraryfolders.vdf"),
        root.join("SteamApps/libraryfolders.vdf"),
        root.join("libraryfolders.vdf"),
    ];
    if let Some(found) = direct.into_iter().find(|path| path.is_file()) {
        return Some(found);
    }
    let steamapps = find_steamapps_dir(root)?;
    let candidate = steamapps.join("libraryfolders.vdf");
    if candidate.is_file() {
        return Some(candidate);
    }
    None
}

fn find_steamapps_dir(root: &Path) -> Option<PathBuf> {
    let direct = [root.join("steamapps"), root.join("SteamApps")];
    if let Some(found) = direct.into_iter().find(|path| path.is_dir()) {
        return Some(found);
    }
    fs::read_dir(root).ok()?.filter_map(Result::ok).find_map(|entry| {
        let path = entry.path();
        if path.is_dir()
            && entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case("steamapps")
        {
            Some(path)
        } else {
            None
        }
    })
}

fn is_appmanifest(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let lower = name.to_lowercase();
    lower.starts_with("appmanifest_") && lower.ends_with(".acf")
}

fn library_folder_paths(doc: &Value) -> Vec<PathBuf> {
    let scope = doc
        .get_object("libraryfolders")
        .or_else(|| doc.get_object("LibraryFolders"))
        .unwrap_or(doc);
    let mut paths: Vec<PathBuf> = Vec::new();
    collect_library_paths(scope, &mut paths);
    let mut seen = HashSet::new();
    paths.retain(|path| seen.insert(path_key(path)));
    paths
}

fn collect_library_paths(value: &Value, out: &mut Vec<PathBuf>) {
    let Value::Object(entries) = value else {
        return;
    };
    for (key, child) in entries {
        match child {
            Value::String(text) if key.eq_ignore_ascii_case("path") => {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    out.push(PathBuf::from(trimmed));
                }
            }
            Value::String(text) if key.parse::<u32>().is_ok() => {
                let trimmed = text.trim();
                if !trimmed.is_empty()
                    && (Path::new(trimmed).is_absolute()
                        || trimmed.contains('/')
                        || trimmed.contains('\\'))
                {
                    out.push(PathBuf::from(trimmed));
                }
            }
            Value::Object(_) => collect_library_paths(child, out),
            Value::String(_) => {}
        }
    }
}

fn parse_manifest(manifest: &Path, steamapps: &Path) -> Result<Option<Game>, String> {
    let text = fs::read_to_string(manifest).map_err(|err| format!("unreadable ({err})"))?;
    let doc = vdf::parse(&text).map_err(|err| err.to_string())?;
    let state = doc.get_object("AppState").unwrap_or(&doc);
    let appid = state.get_str("appid").unwrap_or("").trim().to_string();
    let name = state.get_str("name").unwrap_or("").trim().to_string();
    let install_name = state.get_str("installdir").unwrap_or("").trim().to_string();

    if appid.is_empty() || name.is_empty() {
        return Err("missing appid or name".to_string());
    }
    if is_technical_entry(&appid, &name) {
        return Ok(None);
    }
    if install_name.is_empty() {
        return Err(format!("{name} has no install folder"));
    }
    let install_dir = if Path::new(&install_name).is_absolute() {
        PathBuf::from(&install_name)
    } else {
        steamapps.join("common").join(&install_name)
    };
    if !install_dir.is_dir() {
        return Err(format!("install folder missing for {name}"));
    }

    let executable = executable::find_executable(&install_dir, &name).unwrap_or_default();
    let needs_executable = executable.as_os_str().is_empty();
    let launch_kind = if needs_executable {
        LaunchKind::Direct
    } else {
        launch_kind_for_executable(&executable)
    };
    let listed_size = state
        .get_str("SizeOnDisk")
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let size_bytes = if listed_size > 0 {
        listed_size
    } else {
        executable::dir_size(&install_dir)
    };

    Ok(Some(Game {
        id: game_id(Store::Steam, &appid),
        title: name,
        store: Store::Steam,
        app_id: Some(appid),
        install_dir,
        executable,
        args: Vec::new(),
        launch_kind,
        size_bytes,
        source: manifest.to_string_lossy().into_owned(),
        needs_executable,
    }))
}

fn is_technical_entry(appid: &str, name: &str) -> bool {
    if SKIP_APPIDS.contains(&appid) {
        return true;
    }
    let lower = name.to_lowercase();
    [
        "proton",
        "steam linux runtime",
        "steamworks common redistributables",
        "steamvr",
        "steam controller",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_home(name: &str) -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "ruster-steam-test-{}-{name}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    fn manifest(appid: &str, name: &str, install_dir: &str, size: u64) -> String {
        format!(
            "\"AppState\"\n{{\n  \"appid\" \"{appid}\"\n  \"name\" \"{name}\"\n  \"installdir\" \"{install_dir}\"\n  \"SizeOnDisk\" \"{size}\"\n}}\n"
        )
    }

    fn vdf_path(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "\\\\")
    }

    #[test]
    fn scans_home_steam_root_and_library_folders_entries() {
        let home = temp_home("home");
        let steam = home.join(".steam/steam");
        let library = home.join("Games/SteamLibrary");

        let p2 = steam.join("steamapps/common/Portal 2");
        write(&p2.join("Portal 2.exe"), "MZlarge-game-binary");
        write(&p2.join("unins000.exe"), "MZuninstaller");
        write(
            &steam.join("steamapps/appmanifest_620.acf"),
            &manifest("620", "Portal 2", "Portal 2", 0),
        );

        let drift = library.join("steamapps/common/Neon Drift");
        write(&drift.join("Neon Drift.exe"), "MZgame");
        write(&drift.join("UnityCrashHandler64.exe"), "MZcrash");
        write(
            &library.join("steamapps/appmanifest_999.acf"),
            &manifest("999", "Neon Drift", "Neon Drift", 4096),
        );

        let proton = steam.join("steamapps/common/Proton 9.0");
        write(&proton.join("proton"), "#!/bin/sh\n");
        write(
            &steam.join("steamapps/appmanifest_777.acf"),
            &manifest("777", "Proton 9.0", "Proton 9.0", 10),
        );

        write(
            &steam.join("steamapps/appmanifest_888.acf"),
            &manifest("888", "Missing Game", "Missing Game", 10),
        );

        write(
            &steam.join("steamapps/libraryfolders.vdf"),
            &format!(
                "\"libraryfolders\"\n{{\n \"0\" {{ \"path\" \"{}\" }}\n \"1\" {{ \"path\" \"{}\" }}\n}}\n",
                vdf_path(&steam),
                vdf_path(&library)
            ),
        );

        let env = ScanEnv::for_home(&home);
        let chunk = scan(&env);

        assert_eq!(chunk.games.len(), 2, "warnings: {:?}", chunk.warnings);
        let portal = chunk.games.iter().find(|game| game.id == game_id(Store::Steam, "620")).unwrap();
        assert_eq!(portal.title, "Portal 2");
        assert_eq!(portal.executable, p2.join("Portal 2.exe"));
        assert!(!portal.needs_executable);
        let expected_kind = if cfg!(target_os = "linux") {
            LaunchKind::Proton
        } else {
            LaunchKind::Direct
        };
        assert_eq!(portal.launch_kind, expected_kind);

        let neon = chunk.games.iter().find(|game| game.id == game_id(Store::Steam, "999")).unwrap();
        assert_eq!(neon.size_bytes, 4096);
        assert_eq!(neon.executable, drift.join("Neon Drift.exe"));
        assert_eq!(neon.app_id.as_deref(), Some("999"));
        assert_eq!(neon.store, Store::Steam);

        assert_eq!(chunk.roots.len(), 2);
        assert!(chunk.roots.iter().all(|root| root.game_count == 1));
        assert!(chunk.warnings.iter().any(|warning| warning.contains("Missing Game")));
        assert!(chunk.games.iter().all(|game| !game.title.contains("Proton")));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn accepts_old_library_folders_format_and_explicit_roots() {
        let dir = temp_home("explicit");
        let root = dir.join("Steam");
        let old_library = dir.join("OldLibrary");
        let game_dir = old_library.join("steamapps/common/Old Game");
        write(&game_dir.join("Old Game.exe"), "MZgame");
        write(
            &old_library.join("steamapps/appmanifest_42.acf"),
            &manifest("42", "Old Game", "Old Game", 100),
        );
        write(
            &root.join("steamapps/libraryfolders.vdf"),
            &format!(
                "\"LibraryFolders\"\n{{\n \"TimeNextStatsReport\" \"1\"\n \"1\" \"{}\"\n}}\n",
                vdf_path(&old_library)
            ),
        );
        fs::create_dir_all(root.join("steamapps")).unwrap();

        let mut env = ScanEnv::default();
        env.steam_roots.push(root);
        let chunk = scan(&env);
        assert_eq!(chunk.games.len(), 1);
        assert_eq!(chunk.games[0].title, "Old Game");
        assert_eq!(chunk.roots[0].path, old_library);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn game_without_launchable_executable_is_kept_with_flag() {
        let home = temp_home("noexe");
        let steam = home.join(".steam/steam");
        let install = steam.join("steamapps/common/Quiet Game");
        fs::create_dir_all(install.join("data")).unwrap();
        write(&install.join("data/readme.txt"), "no executable here");
        write(
            &steam.join("steamapps/appmanifest_1234.acf"),
            &manifest("1234", "Quiet Game", "Quiet Game", 0),
        );
        let chunk = scan(&ScanEnv::for_home(&home));
        assert_eq!(chunk.games.len(), 1);
        assert!(chunk.games[0].needs_executable);
        assert!(chunk.games[0].executable.as_os_str().is_empty());
        assert_eq!(chunk.games[0].launch_kind, LaunchKind::Direct);
        let _ = fs::remove_dir_all(&home);
    }
}
