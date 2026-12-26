use super::executable;
use super::{ScanChunk, ScanEnv};
use crate::model::{game_id, launch_kind_for_executable, Game, LaunchKind, LibraryRoot, Store};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub fn scan_epic(env: &ScanEnv) -> ScanChunk {
    let mut chunk = ScanChunk::default();
    let mut root_counts: BTreeMap<PathBuf, usize> = BTreeMap::new();

    for manifest in epic_manifest_files(env) {
        scan_epic_manifest(&manifest, &mut chunk, &mut root_counts);
    }

    chunk.roots = root_counts
        .into_iter()
        .map(|(path, game_count)| LibraryRoot {
            store: Store::Epic,
            path,
            game_count,
            source: "Epic Games Launcher".to_string(),
        })
        .collect();
    chunk
}

pub fn scan_heroic(env: &ScanEnv) -> ScanChunk {
    let mut chunk = ScanChunk::default();
    let mut root_counts: BTreeMap<(Store, PathBuf), usize> = BTreeMap::new();

    for config_dir in heroic_config_dirs(env) {
        let (epic_files, gog_files) = heroic_installed_files(&config_dir);
        for file in epic_files {
            scan_heroic_installed(&file, Store::Epic, &mut chunk, &mut root_counts);
        }
        for file in gog_files {
            scan_heroic_installed(&file, Store::Gog, &mut chunk, &mut root_counts);
        }
    }

    chunk.roots = root_counts
        .into_iter()
        .map(|((store, path), game_count)| LibraryRoot {
            store,
            path,
            game_count,
            source: "Heroic".to_string(),
        })
        .collect();
    chunk
}

fn epic_manifest_files(env: &ScanEnv) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = env.epic_manifest_dirs.clone();
    if let Some(program_data) = &env.program_data {
        dirs.push(
            program_data
                .join("Epic")
                .join("EpicGamesLauncher")
                .join("Data")
                .join("Manifests"),
        );
        dirs.push(
            program_data
                .join("Epic")
                .join("EpicGamesLauncher")
                .join("Portal")
                .join("Manifests"),
        );
    }

    let mut files = Vec::new();
    let mut seen_dirs = HashSet::new();
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        let dir_key = canonical_or_self(&dir);
        if !seen_dirs.insert(dir_key) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let is_item = path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("item"))
                .unwrap_or(false);
            if is_item {
                files.push(path);
            }
        }
    }

    files.sort();
    let mut seen_files = HashSet::new();
    files.retain(|path| seen_files.insert(canonical_or_self(path)));
    files
}

fn scan_epic_manifest(
    path: &Path,
    chunk: &mut ScanChunk,
    root_counts: &mut BTreeMap<PathBuf, usize>,
) {
    let label = file_label(path);
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => {
            chunk
                .warnings
                .push(format!("Skipped unreadable Epic manifest: {label}"));
            return;
        }
    };
    let value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => {
            chunk
                .warnings
                .push(format!("Skipped Epic manifest with invalid JSON: {label}"));
            return;
        }
    };
    if !value.is_object() {
        chunk
            .warnings
            .push(format!("Skipped Epic manifest with invalid JSON: {label}"));
        return;
    }

    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let title = text_field(&value, &["DisplayName"])
        .or_else(|| non_empty(stem.clone()))
        .unwrap_or_else(|| "Epic Game".to_string());
    let app_name = text_field(&value, &["AppName"])
        .or_else(|| non_empty(stem))
        .unwrap_or_else(|| title.clone());

    let install_dir = match text_field(&value, &["InstallLocation"]).map(PathBuf::from) {
        Some(dir) if dir.is_dir() => dir,
        _ => {
            chunk.warnings.push(format!(
                "Skipped Epic manifest {label}: install folder is missing"
            ));
            return;
        }
    };

    let mut executable = PathBuf::new();
    if let Some(raw_executable) = text_field(&value, &["LaunchExecutable"]) {
        let candidate = resolve_in_dir(&install_dir, &raw_executable);
        if candidate.is_file() {
            executable = candidate;
        }
    }
    if executable.as_os_str().is_empty() {
        if let Some(found) = executable::find_executable(&install_dir, &title) {
            executable = found;
        }
    }
    let needs_executable = executable.as_os_str().is_empty();
    let launch_kind = if needs_executable {
        LaunchKind::Direct
    } else {
        launch_kind_for_executable(&executable)
    };
    let size_bytes = size_field(&value, &["InstallSize"])
        .filter(|size| *size > 0)
        .unwrap_or_else(|| executable::dir_size(&install_dir));

    chunk.games.push(Game {
        id: game_id(Store::Epic, &app_name),
        title,
        store: Store::Epic,
        app_id: Some(app_name),
        install_dir: install_dir.clone(),
        executable,
        args: Vec::new(),
        launch_kind,
        size_bytes,
        source: path.display().to_string(),
        needs_executable,
    });
    *root_counts.entry(install_parent(&install_dir)).or_insert(0) += 1;
}

fn heroic_config_dirs(env: &ScanEnv) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = env.heroic_config_dirs.clone();
    if let Some(xdg_config_home) = &env.xdg_config_home {
        candidates.push(xdg_config_home.join("heroic"));
    }
    if let Some(home) = &env.home {
        candidates.push(home.join(".config").join("heroic"));
        candidates.push(
            home.join(".var")
                .join("app")
                .join("com.heroicgameslauncher.hgl")
                .join("config")
                .join("heroic"),
        );
        candidates.push(
            home.join("Library")
                .join("Application Support")
                .join("heroic"),
        );
    }

    let mut dirs = Vec::new();
    let mut seen = HashSet::new();
    for dir in candidates {
        if !dir.is_dir() {
            continue;
        }
        if seen.insert(canonical_or_self(&dir)) {
            dirs.push(dir);
        }
    }
    dirs
}

fn heroic_installed_files(config_dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let epic = [
        config_dir
            .join("legendaryConfig")
            .join("legendary")
            .join("installed.json"),
        config_dir.join("legendary").join("installed.json"),
    ];
    let gog = [
        config_dir.join("gog_store").join("installed.json"),
        config_dir.join("gogStore").join("installed.json"),
    ];
    (
        epic.into_iter().filter(|path| path.is_file()).collect(),
        gog.into_iter().filter(|path| path.is_file()).collect(),
    )
}

fn scan_heroic_installed(
    path: &Path,
    store: Store,
    chunk: &mut ScanChunk,
    root_counts: &mut BTreeMap<(Store, PathBuf), usize>,
) {
    let label = file_label(path);
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => {
            chunk
                .warnings
                .push(format!("Skipped unreadable Heroic install file: {label}"));
            return;
        }
    };
    let value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => {
            chunk.warnings.push(format!(
                "Skipped Heroic install file with invalid JSON: {label}"
            ));
            return;
        }
    };

    for (map_key, entry) in installed_entries(&value) {
        if !entry.is_object() {
            continue;
        }
        let title_opt = text_field(entry, &["title"]);
        let app_key = text_field(entry, &["app_name", "appName"])
            .or_else(|| map_key.filter(|key| !key.trim().is_empty()))
            .or_else(|| title_opt.clone());
        let Some(app_key) = app_key else {
            continue;
        };
        let title = title_opt.unwrap_or_else(|| app_key.clone());

        let install_dir = match text_field(entry, &["install_path", "installPath"]) {
            Some(raw) => PathBuf::from(raw),
            None => {
                chunk.warnings.push(format!(
                    "Skipped Heroic game \"{title}\": no install folder recorded"
                ));
                continue;
            }
        };
        if !install_dir.is_dir() {
            chunk.warnings.push(format!(
                "Skipped Heroic game \"{title}\": install folder is missing"
            ));
            continue;
        }

        let mut executable = PathBuf::new();
        if let Some(raw_executable) = text_field(entry, &["executable"]) {
            let candidate = resolve_in_dir(&install_dir, &raw_executable);
            if candidate.is_file() {
                executable = candidate;
            }
        }
        if executable.as_os_str().is_empty() {
            if let Some(found) = executable::find_executable(&install_dir, &title) {
                executable = found;
            }
        }
        let needs_executable = executable.as_os_str().is_empty();
        let launch_kind = if needs_executable {
            LaunchKind::Direct
        } else {
            launch_kind_for_executable(&executable)
        };
        let size_bytes = size_field(entry, &["install_size", "installSize"])
            .filter(|size| *size > 0)
            .unwrap_or_else(|| executable::dir_size(&install_dir));

        chunk.games.push(Game {
            id: game_id(store, &app_key),
            title,
            store,
            app_id: Some(app_key),
            install_dir: install_dir.clone(),
            executable,
            args: Vec::new(),
            launch_kind,
            size_bytes,
            source: path.display().to_string(),
            needs_executable,
        });
        *root_counts
            .entry((store, install_parent(&install_dir)))
            .or_insert(0) += 1;
    }
}

fn installed_entries(value: &Value) -> Vec<(Option<String>, &Value)> {
    match value {
        Value::Array(items) => items.iter().map(|item| (None, item)).collect(),
        Value::Object(map) => {
            if let Some(games) = map.get("games") {
                match games {
                    Value::Array(items) => items.iter().map(|item| (None, item)).collect(),
                    Value::Object(inner) => inner
                        .iter()
                        .map(|(key, item)| (Some(key.clone()), item))
                        .collect(),
                    _ => Vec::new(),
                }
            } else {
                map.iter()
                    .map(|(key, item)| (Some(key.clone()), item))
                    .collect()
            }
        }
        _ => Vec::new(),
    }
}

fn text_field(value: &Value, keys: &[&str]) -> Option<String> {
    let object = value.as_object()?;
    for key in keys {
        let Some(item) = object.get(*key) else {
            continue;
        };
        let text = match item {
            Value::String(text) => text.trim().to_string(),
            Value::Number(number) => number.to_string(),
            _ => String::new(),
        };
        if !text.is_empty() {
            return Some(text);
        }
    }
    None
}

fn size_field(value: &Value, keys: &[&str]) -> Option<u64> {
    let object = value.as_object()?;
    for key in keys {
        let Some(item) = object.get(*key) else {
            continue;
        };
        let parsed = match item {
            Value::Number(number) => number
                .as_u64()
                .or_else(|| number.as_f64().map(|float| float.max(0.0) as u64)),
            Value::String(text) => text.trim().parse::<u64>().ok().or_else(|| {
                text.trim()
                    .parse::<f64>()
                    .ok()
                    .map(|float| float.max(0.0) as u64)
            }),
            _ => None,
        };
        if let Some(size) = parsed {
            return Some(size);
        }
    }
    None
}

fn resolve_in_dir(base: &Path, raw: &str) -> PathBuf {
    let candidate = Path::new(raw);
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        base.join(candidate)
    }
}

fn install_parent(install_dir: &Path) -> PathBuf {
    install_dir
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| install_dir.to_path_buf())
}

fn canonical_or_self(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn non_empty(text: String) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{game_id, Store};

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ruster-scan-stores-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    #[test]
    fn epic_manifest_uses_launch_executable_and_reports_root() {
        let home = temp_dir("epic-launch");
        let manifests = home.join("epic-manifests");
        let install = home.join("games").join("Alpha");
        let exe = install.join("Binaries").join("Win64").join("Alpha.exe");
        write_file(&exe, b"MZfake");
        let manifest = manifests.join("Alpha.item");
        let manifest_json = serde_json::json!({
            "DisplayName": "Alpha Game",
            "InstallLocation": install,
            "LaunchExecutable": "Binaries/Win64/Alpha.exe",
            "AppName": "AlphaApp",
            "InstallSize": 12345
        });
        write_file(
            &manifest,
            serde_json::to_string(&manifest_json).unwrap().as_bytes(),
        );

        let mut env = ScanEnv::for_home(&home);
        env.epic_manifest_dirs = vec![manifests.clone()];
        let chunk = scan_epic(&env);

        assert_eq!(chunk.games.len(), 1);
        let game = &chunk.games[0];
        assert_eq!(game.store, Store::Epic);
        assert_eq!(game.id, game_id(Store::Epic, "AlphaApp"));
        assert_eq!(game.app_id.as_deref(), Some("AlphaApp"));
        assert_eq!(game.title, "Alpha Game");
        assert_eq!(game.install_dir, install);
        assert_eq!(game.executable, exe);
        assert_eq!(game.launch_kind, launch_kind_for_executable(&exe));
        assert_eq!(game.size_bytes, 12345);
        assert_eq!(game.source, manifest.display().to_string());
        assert!(!game.needs_executable);
        assert!(game.args.is_empty());

        assert_eq!(chunk.roots.len(), 1);
        let root = &chunk.roots[0];
        assert_eq!(root.store, Store::Epic);
        assert_eq!(root.path, home.join("games"));
        assert_eq!(root.game_count, 1);
        assert_eq!(root.source, "Epic Games Launcher");
        assert!(chunk.warnings.is_empty());

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn epic_manifest_falls_back_to_find_executable() {
        let home = temp_dir("epic-fallback");
        let manifests = home.join("epic-manifests");
        let install = home.join("games").join("Beta");
        let nested_exe = install.join("nested").join("Beta Game.exe");
        write_file(&nested_exe, b"MZfake");
        let manifest = manifests.join("Beta.item");
        let manifest_json = serde_json::json!({
            "DisplayName": "Beta Game",
            "InstallLocation": install,
            "LaunchExecutable": "Missing/Beta.exe",
            "AppName": "BetaApp"
        });
        write_file(
            &manifest,
            serde_json::to_string(&manifest_json).unwrap().as_bytes(),
        );

        let mut env = ScanEnv::for_home(&home);
        env.epic_manifest_dirs = vec![manifests];
        let chunk = scan_epic(&env);

        assert_eq!(chunk.games.len(), 1);
        let game = &chunk.games[0];
        assert_eq!(game.id, game_id(Store::Epic, "BetaApp"));
        assert_eq!(game.title, "Beta Game");
        assert!(
            game.executable.is_file(),
            "executable should exist: {:?}",
            game.executable
        );
        assert!(!game.needs_executable);
        assert!(chunk.warnings.is_empty());

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn heroic_legendary_parses_executable_and_warns_on_missing_install() {
        let home = temp_dir("heroic-legendary");
        let config = home.join(".config").join("heroic");
        let install = home.join("games").join("Legend");
        let exe = install.join("Binaries").join("Win64").join("Legend.exe");
        write_file(&exe, b"MZfake");
        let installed = config.join("legendary").join("installed.json");
        let data = serde_json::json!({
            "LegendApp": {
                "app_name": "LegendApp",
                "title": "Legend Game",
                "install_path": install,
                "executable": "Binaries/Win64/Legend.exe",
                "install_size": "5000"
            },
            "BrokenApp": {
                "app_name": "BrokenApp",
                "title": "Broken Game",
                "install_path": home.join("games").join("Missing"),
                "executable": "ignored.exe"
            }
        });
        write_file(&installed, serde_json::to_string(&data).unwrap().as_bytes());

        let env = ScanEnv::for_home(&home);
        let chunk = scan_heroic(&env);

        assert_eq!(chunk.games.len(), 1);
        let game = &chunk.games[0];
        assert_eq!(game.store, Store::Epic);
        assert_eq!(game.id, game_id(Store::Epic, "LegendApp"));
        assert_eq!(game.app_id.as_deref(), Some("LegendApp"));
        assert_eq!(game.title, "Legend Game");
        assert_eq!(game.install_dir, install);
        assert_eq!(game.executable, exe);
        assert_eq!(game.size_bytes, 5000);
        assert_eq!(game.source, installed.display().to_string());
        assert!(!game.needs_executable);

        assert_eq!(chunk.roots.len(), 1);
        let root = &chunk.roots[0];
        assert_eq!(root.store, Store::Epic);
        assert_eq!(root.path, home.join("games"));
        assert_eq!(root.game_count, 1);
        assert_eq!(root.source, "Heroic");

        assert_eq!(chunk.warnings.len(), 1);
        assert!(chunk.warnings[0].contains("Broken Game"));

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn heroic_gog_games_array_and_missing_executable_flag() {
        let home = temp_dir("heroic-gog");
        let config = home.join(".config").join("heroic");
        let install = home.join("gog").join("GogGame");
        let exe = install.join("game.exe");
        write_file(&exe, b"MZfake");
        let no_exe_install = home.join("gog").join("NoExe");
        fs::create_dir_all(&no_exe_install).unwrap();
        let installed = config.join("gog_store").join("installed.json");
        let data = serde_json::json!({
            "games": [
                {
                    "appName": "gog123",
                    "title": "Gog Game",
                    "install_path": install,
                    "executable": "game.exe",
                    "install_size": 700
                },
                {
                    "app_name": "gog456",
                    "title": "No Executable",
                    "install_path": no_exe_install,
                    "executable": null
                }
            ]
        });
        write_file(&installed, serde_json::to_string(&data).unwrap().as_bytes());

        let env = ScanEnv::for_home(&home);
        let chunk = scan_heroic(&env);

        assert_eq!(chunk.games.len(), 2);
        let gog = chunk
            .games
            .iter()
            .find(|game| game.app_id.as_deref() == Some("gog123"))
            .unwrap();
        assert_eq!(gog.store, Store::Gog);
        assert_eq!(gog.id, game_id(Store::Gog, "gog123"));
        assert_eq!(gog.title, "Gog Game");
        assert_eq!(gog.install_dir, install);
        assert_eq!(gog.executable, exe);
        assert_eq!(gog.size_bytes, 700);
        assert_eq!(gog.source, installed.display().to_string());
        assert!(!gog.needs_executable);

        let no_exe = chunk
            .games
            .iter()
            .find(|game| game.app_id.as_deref() == Some("gog456"))
            .unwrap();
        assert_eq!(no_exe.store, Store::Gog);
        assert_eq!(no_exe.id, game_id(Store::Gog, "gog456"));
        assert!(no_exe.executable.as_os_str().is_empty());
        assert!(no_exe.needs_executable);
        assert_eq!(no_exe.launch_kind, LaunchKind::Direct);

        assert_eq!(chunk.roots.len(), 1);
        let root = &chunk.roots[0];
        assert_eq!(root.store, Store::Gog);
        assert_eq!(root.path, home.join("gog"));
        assert_eq!(root.game_count, 2);
        assert_eq!(root.source, "Heroic");
        assert!(chunk.warnings.is_empty());

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn invalid_manifests_become_warnings() {
        let home = temp_dir("epic-invalid");
        let manifests = home.join("epic-manifests");
        write_file(&manifests.join("broken.item"), b"{ not json");
        write_file(
            &manifests.join("missing.item"),
            br#"{"DisplayName":"Missing","InstallLocation":"/does/not/exist","AppName":"MissingApp"}"#,
        );

        let mut env = ScanEnv::for_home(&home);
        env.epic_manifest_dirs = vec![manifests];
        let chunk = scan_epic(&env);

        assert!(chunk.games.is_empty());
        assert!(chunk.roots.is_empty());
        assert_eq!(chunk.warnings.len(), 2);
        assert!(chunk
            .warnings
            .iter()
            .any(|warning| warning.contains("broken.item")));
        assert!(chunk
            .warnings
            .iter()
            .any(|warning| warning.contains("missing.item")));

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn heroic_accepts_plain_array_and_uses_find_executable_fallback() {
        let home = temp_dir("heroic-array");
        let config = home.join("heroic");
        let install = home.join("games").join("ArrayGame");
        let exe = install.join("nested").join("Array Game.exe");
        write_file(&exe, b"MZfake");
        let installed = config
            .join("legendaryConfig")
            .join("legendary")
            .join("installed.json");
        let data = serde_json::json!([
            {
                "appName": "ArrayApp",
                "title": "Array Game",
                "installPath": install
            }
        ]);
        write_file(&installed, serde_json::to_string(&data).unwrap().as_bytes());

        let mut env = ScanEnv::for_home(&home);
        env.heroic_config_dirs = vec![config];
        let chunk = scan_heroic(&env);

        assert_eq!(chunk.games.len(), 1);
        let game = &chunk.games[0];
        assert_eq!(game.store, Store::Epic);
        assert_eq!(game.id, game_id(Store::Epic, "ArrayApp"));
        assert_eq!(game.title, "Array Game");
        assert!(game.executable.is_file());
        assert!(!game.needs_executable);

        let _ = fs::remove_dir_all(&home);
    }
}
