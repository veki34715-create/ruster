use super::executable;
use super::{path_key, ScanChunk, ScanEnv};
use crate::model::{game_id, launch_kind_for_executable, Game, LibraryRoot, Store};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub fn scan_itch(env: &ScanEnv) -> ScanChunk {
    let roots = library_roots(
        &env.itch_roots,
        &[
            env.appdata.as_ref().map(|dir| dir.join("itch/apps")),
            env.home
                .as_ref()
                .map(|dir| dir.join("Library/Application Support/itch/apps")),
            env.xdg_config_home
                .as_ref()
                .map(|dir| dir.join("itch/apps")),
        ],
    );
    scan_game_folders(Store::Itch, &roots, "itch.io", |_| true)
}

pub fn scan_ea(env: &ScanEnv) -> ScanChunk {
    let roots = library_roots(
        &env.ea_roots,
        &[
            env.program_files.as_ref().map(|dir| dir.join("EA Games")),
            env.program_files_x86
                .as_ref()
                .map(|dir| dir.join("EA Games")),
            env.program_files_x86
                .as_ref()
                .map(|dir| dir.join("Origin Games")),
            env.program_files
                .as_ref()
                .map(|dir| dir.join("Origin Games")),
        ],
    );
    scan_game_folders(Store::Ea, &roots, "EA App", |_| true)
}

pub fn scan_ubisoft(env: &ScanEnv) -> ScanChunk {
    let roots = library_roots(
        &env.ubisoft_roots,
        &[
            env.program_files_x86
                .as_ref()
                .map(|dir| dir.join("Ubisoft/Ubisoft Game Launcher/games")),
            env.program_files
                .as_ref()
                .map(|dir| dir.join("Ubisoft/Ubisoft Game Launcher/games")),
        ],
    );
    scan_game_folders(Store::Ubisoft, &roots, "Ubisoft Connect", |_| true)
}

pub fn scan_battlenet(env: &ScanEnv) -> ScanChunk {
    let roots = library_roots(
        &env.battlenet_roots,
        &[env.program_files_x86.clone(), env.program_files.clone()],
    );
    scan_game_folders(Store::Battlenet, &roots, "Battle.net", |dir| {
        let name = dir
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if matches!(
            name.as_str(),
            "battle.net" | "battle.net agent" | "blizzard entertainment"
        ) {
            return false;
        }
        [".build.info", ".product.db", ".flavor.info"]
            .iter()
            .any(|marker| dir.join(marker).is_file())
    })
}

pub fn scan_xbox(env: &ScanEnv) -> ScanChunk {
    let roots = library_roots(
        &env.xbox_roots,
        &[
            env.program_files
                .as_ref()
                .and_then(|dir| dir.parent())
                .map(|dir| dir.join("XboxGames")),
            env.program_files_x86
                .as_ref()
                .and_then(|dir| dir.parent())
                .map(|dir| dir.join("XboxGames")),
        ],
    );
    let mut chunk = ScanChunk::default();
    for root in roots {
        let mut games = Vec::new();
        for dir in immediate_child_dirs(&root) {
            let Some(name) = dir
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
            else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let content = dir.join("Content");
            let exe_dir = if content.is_dir() {
                content
            } else {
                dir.clone()
            };
            let title = clean_title(&name);
            let hint = xbox_executable_hint(&dir, &exe_dir);
            let Some(exe) =
                executable::find_executable_with_hint(&exe_dir, &title, hint.as_deref())
            else {
                continue;
            };
            let launch_kind = launch_kind_for_executable(&exe);
            games.push(Game {
                id: game_id(Store::Xbox, &path_key(&dir)),
                title,
                store: Store::Xbox,
                app_id: None,
                install_dir: dir,
                executable: exe,
                args: Vec::new(),
                launch_kind,
                size_bytes: executable::dir_size(&exe_dir),
                source: root.display().to_string(),
                needs_executable: false,
            });
        }
        if !games.is_empty() {
            chunk.roots.push(LibraryRoot {
                store: Store::Xbox,
                path: root.clone(),
                game_count: games.len(),
                source: "Xbox install folders".to_string(),
            });
            chunk.games.extend(games);
        }
    }
    chunk
}

pub fn scan_lutris(env: &ScanEnv) -> ScanChunk {
    let dirs = library_roots(
        &env.lutris_config_dirs,
        &[
            env.xdg_config_home
                .as_ref()
                .map(|dir| dir.join("lutris/games")),
            env.xdg_data_home
                .as_ref()
                .map(|dir| dir.join("lutris/games")),
        ],
    );
    let mut chunk = ScanChunk::default();
    let mut seen = HashSet::new();
    let mut root_counts: BTreeMap<PathBuf, usize> = BTreeMap::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .filter(|path| {
                matches!(
                    path.extension()
                        .and_then(|ext| ext.to_str())
                        .map(|ext| ext.to_lowercase())
                        .as_deref(),
                    Some("yml") | Some("yaml")
                )
            })
            .collect();
        files.sort();
        for file in files {
            let Ok(text) = fs::read_to_string(&file) else {
                continue;
            };
            let entry = parse_lutris_file(&file, &text, env);
            let exe = expand_home(&entry.exe, env);
            let exe = if exe.is_absolute() {
                exe
            } else {
                entry.working_dir.join(exe)
            };
            if !exe.is_file() || !executable::is_executable_candidate(&exe) {
                chunk.warnings.push(format!(
                    "Lutris entry skipped because its executable is not runnable directly: {}",
                    file.display()
                ));
                continue;
            }
            let install_dir =
                if !entry.working_dir.as_os_str().is_empty() && entry.working_dir.is_dir() {
                    entry.working_dir.clone()
                } else {
                    exe.parent().map(Path::to_path_buf).unwrap_or_default()
                };
            if !seen.insert(path_key(&install_dir)) {
                continue;
            }
            let title = if entry.name.trim().is_empty() {
                clean_title(
                    &file
                        .file_stem()
                        .map(|stem| stem.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                )
            } else {
                entry.name.clone()
            };
            let parent = install_dir
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| install_dir.clone());
            *root_counts.entry(parent.clone()).or_insert(0) += 1;
            let launch_kind = launch_kind_for_executable(&exe);
            let exe = exe.canonicalize().unwrap_or(exe);
            chunk.games.push(Game {
                id: game_id(Store::Lutris, &path_key(&install_dir)),
                title,
                store: Store::Lutris,
                app_id: entry.slug,
                install_dir,
                executable: exe,
                args: entry.args,
                launch_kind,
                size_bytes: 0,
                source: file.display().to_string(),
                needs_executable: false,
            });
        }
    }
    for (path, game_count) in root_counts {
        chunk.roots.push(LibraryRoot {
            store: Store::Lutris,
            path,
            game_count,
            source: "Lutris".to_string(),
        });
    }
    chunk
}

fn scan_game_folders(
    store: Store,
    roots: &[PathBuf],
    source: &str,
    accept: impl Fn(&Path) -> bool,
) -> ScanChunk {
    let mut chunk = ScanChunk::default();
    let mut seen = HashSet::new();
    for root in roots {
        let mut games = Vec::new();
        for dir in immediate_child_dirs(root) {
            let Some(name) = dir
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
            else {
                continue;
            };
            if name.starts_with('.') || !accept(&dir) {
                continue;
            }
            if !seen.insert(path_key(&dir)) {
                continue;
            }
            let title = clean_title(&name);
            let Some(exe) = executable::find_executable(&dir, &title) else {
                continue;
            };
            games.push(Game {
                id: game_id(store, &path_key(&dir)),
                title,
                store,
                app_id: None,
                install_dir: dir.clone(),
                executable: exe.clone(),
                args: Vec::new(),
                launch_kind: launch_kind_for_executable(&exe),
                size_bytes: executable::dir_size(&dir),
                source: root.display().to_string(),
                needs_executable: false,
            });
        }
        if !games.is_empty() {
            chunk.roots.push(LibraryRoot {
                store,
                path: root.clone(),
                game_count: games.len(),
                source: source.to_string(),
            });
            chunk.games.extend(games);
        }
    }
    chunk
}

fn immediate_child_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

fn clean_title(name: &str) -> String {
    let spaced = name.replace('_', " ");
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.is_empty() {
        name.trim().to_string()
    } else {
        joined
    }
}

fn xbox_executable_hint(dir: &Path, exe_dir: &Path) -> Option<PathBuf> {
    for candidate in [
        dir.join("MicrosoftGame.Config"),
        exe_dir.join("MicrosoftGame.Config"),
    ] {
        let Ok(text) = fs::read_to_string(&candidate) else {
            continue;
        };
        if let Some(value) = xml_attribute(&text, "Executable") {
            let path = PathBuf::from(value);
            if path.is_file() || exe_dir.join(&path).is_file() || dir.join(&path).is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn xml_attribute(text: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=\"");
    let start = text.find(&needle)? + needle.len();
    let end = text[start..].find('"')? + start;
    let value = text[start..end].trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

#[derive(Default)]
struct LutrisEntry {
    exe: PathBuf,
    working_dir: PathBuf,
    args: Vec<String>,
    name: String,
    slug: Option<String>,
}

fn parse_lutris_file(file: &Path, text: &str, env: &ScanEnv) -> LutrisEntry {
    let mut entry = LutrisEntry::default();
    let mut section = String::new();
    for raw in text.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key.trim().trim_start_matches('-').trim();
        let value = unquote(value.trim());
        if indent == 0 {
            if value.is_empty() {
                section = key.to_string();
                continue;
            }
            section.clear();
            match key {
                "name" if !value.is_empty() => entry.name = value.to_string(),
                "game_slug" | "slug" if entry.slug.is_none() && !value.is_empty() => {
                    entry.slug = Some(value.to_string())
                }
                _ => {}
            }
        } else if section == "game" {
            match key {
                "exe" => entry.exe = expand_home(&PathBuf::from(value), env),
                "working_dir" | "directory" if !value.is_empty() => {
                    entry.working_dir = expand_home(&PathBuf::from(value), env)
                }
                "args" => entry.args = split_args(&value),
                _ => {}
            }
        }
    }
    if entry.slug.is_none() {
        entry.slug = file
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .filter(|stem| !stem.is_empty());
    }
    entry
}

fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return value[1..value.len() - 1].to_string();
        }
    }
    value.to_string()
}

fn split_args(value: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for ch in value.chars() {
        match quote {
            Some(open) if ch == open => quote = None,
            Some(_) => current.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
                started = true;
            }
            None if ch.is_whitespace() => {
                if started {
                    args.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            None => {
                current.push(ch);
                started = true;
            }
        }
    }
    if started {
        args.push(current);
    }
    args
}

fn expand_home(path: &Path, env: &ScanEnv) -> PathBuf {
    let text = path.to_string_lossy();
    if text == "~" {
        return env.home.clone().unwrap_or_else(|| path.to_path_buf());
    }
    if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        if let Some(home) = &env.home {
            return home.join(rest);
        }
    }
    path.to_path_buf()
}

fn library_roots(explicit: &[PathBuf], defaults: &[Option<PathBuf>]) -> Vec<PathBuf> {
    let candidates: Vec<PathBuf> = if explicit.is_empty() {
        defaults.iter().flatten().cloned().collect()
    } else {
        explicit.to_vec()
    };
    let mut seen = HashSet::new();
    let mut roots = Vec::new();
    for root in candidates {
        if seen.insert(path_key(&root)) {
            roots.push(root);
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Config;
    use crate::scan::import_library;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "ruster-launchers-test-{}-{name}-{n}",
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

    fn make_runnable(path: &Path, body: &str) {
        write(path, body);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn itch_apps_direct_subfolders_become_games() {
        let home = temp_dir("itch");
        let apps = home.join("itch/apps");
        make_runnable(
            &apps.join("Glasshouse/Glasshouse.sh"),
            "#!/bin/sh\nexit 0\n",
        );
        write(&apps.join("Readme/notes.txt"), "not a game");

        let env = ScanEnv {
            itch_roots: vec![apps.clone()],
            ..ScanEnv::default()
        };
        let chunk = scan_itch(&env);
        assert_eq!(chunk.games.len(), 1, "warnings: {:?}", chunk.warnings);
        let game = &chunk.games[0];
        assert_eq!(game.title, "Glasshouse");
        assert_eq!(game.store, Store::Itch);
        assert_eq!(game.install_dir, apps.join("Glasshouse"));
        assert_eq!(
            game.executable,
            apps.join("Glasshouse/Glasshouse.sh")
                .canonicalize()
                .unwrap()
        );
        assert_eq!(
            game.id,
            game_id(Store::Itch, &path_key(&apps.join("Glasshouse")))
        );
        assert_eq!(chunk.roots.len(), 1);
        assert_eq!(chunk.roots[0].store, Store::Itch);
        assert_eq!(chunk.roots[0].game_count, 1);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn ea_and_ubisoft_folders_become_games() {
        let home = temp_dir("ea-ubisoft");
        let ea_root = home.join("EA Games");
        make_runnable(&ea_root.join("It Takes Two/Two.sh"), "#!/bin/sh\nexit 0\n");
        fs::create_dir_all(ea_root.join("Empty")).unwrap();
        let ubisoft_root = home.join("Ubisoft Game Launcher/games");
        make_runnable(
            &ubisoft_root.join("Anno 1800/Anno.sh"),
            "#!/bin/sh\nexit 0\n",
        );

        let env = ScanEnv {
            ea_roots: vec![ea_root.clone()],
            ubisoft_roots: vec![ubisoft_root.clone()],
            ..ScanEnv::default()
        };
        let ea = scan_ea(&env);
        assert_eq!(ea.games.len(), 1);
        assert_eq!(ea.games[0].store, Store::Ea);
        assert_eq!(ea.games[0].title, "It Takes Two");
        assert_eq!(ea.roots[0].path, ea_root);
        let ubisoft = scan_ubisoft(&env);
        assert_eq!(ubisoft.games.len(), 1);
        assert_eq!(ubisoft.games[0].store, Store::Ubisoft);
        assert_eq!(ubisoft.games[0].title, "Anno 1800");
        assert_eq!(ubisoft.roots[0].source, "Ubisoft Connect");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn battlenet_only_accepts_blizzard_marked_folders() {
        let home = temp_dir("battlenet");
        let root = home.join("Program Files (x86)");
        write(&root.join("Overwatch/.build.info"), "build");
        make_runnable(&root.join("Overwatch/Overwatch.sh"), "#!/bin/sh\nexit 0\n");
        write(&root.join("Battle.net/.build.info"), "agent");
        make_runnable(
            &root.join("Battle.net/Battle.net.sh"),
            "#!/bin/sh\nexit 0\n",
        );
        make_runnable(
            &root.join("SomeOtherApp/SomeOtherApp.sh"),
            "#!/bin/sh\nexit 0\n",
        );

        let env = ScanEnv {
            battlenet_roots: vec![root.clone()],
            ..ScanEnv::default()
        };
        let chunk = scan_battlenet(&env);
        assert_eq!(chunk.games.len(), 1, "warnings: {:?}", chunk.warnings);
        assert_eq!(chunk.games[0].title, "Overwatch");
        assert_eq!(chunk.games[0].store, Store::Battlenet);
        assert_eq!(chunk.roots[0].path, root);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn xbox_games_resolve_from_content_folder_and_config() {
        let home = temp_dir("xbox");
        let root = home.join("XboxGames");
        let game_dir = root.join("Forza Horizon 5");
        write(
            &game_dir.join("Content/MicrosoftGame.Config"),
            "<Game><ShellProperties><Application Executable=\"Forza.sh\" /></ShellProperties></Game>",
        );
        make_runnable(&game_dir.join("Content/Forza.sh"), "#!/bin/sh\nexit 0\n");
        fs::create_dir_all(root.join("Empty Game/Content")).unwrap();

        let env = ScanEnv {
            xbox_roots: vec![root.clone()],
            ..ScanEnv::default()
        };
        let chunk = scan_xbox(&env);
        assert_eq!(chunk.games.len(), 1, "warnings: {:?}", chunk.warnings);
        let game = &chunk.games[0];
        assert_eq!(game.title, "Forza Horizon 5");
        assert_eq!(game.store, Store::Xbox);
        assert_eq!(game.install_dir, game_dir);
        assert_eq!(
            game.executable,
            game_dir.join("Content/Forza.sh").canonicalize().unwrap()
        );
        assert_eq!(chunk.roots[0].game_count, 1);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn lutris_yml_entries_are_imported_and_wine_only_ones_skipped() {
        let home = temp_dir("lutris");
        let game_dir = home.join("Games/Celeste");
        make_runnable(&game_dir.join("Celeste.sh"), "#!/bin/sh\nexit 0\n");
        let games_dir = home.join(".config/lutris/games");
        write(
            &games_dir.join("celeste.yml"),
            &format!(
                "game:\n  exe: '{}'\n  working_dir: {}\n  args: --fullscreen \"--save-dir /tmp/save\"\ngame_slug: celeste\nname: Celeste\nrunner: linux\n",
                game_dir.join("Celeste.sh").display(),
                game_dir.display()
            ),
        );
        write(
            &games_dir.join("old-windows-game.yml"),
            "game:\n  exe: C:/Games/old.exe\ngame_slug: old\nname: Old Game\nrunner: wine\n",
        );
        let env = ScanEnv {
            home: Some(home.clone()),
            xdg_config_home: Some(home.join(".config")),
            lutris_config_dirs: vec![games_dir.clone()],
            ..ScanEnv::default()
        };
        let chunk = scan_lutris(&env);
        assert_eq!(chunk.games.len(), 1, "warnings: {:?}", chunk.warnings);
        let game = &chunk.games[0];
        assert_eq!(game.title, "Celeste");
        assert_eq!(game.store, Store::Lutris);
        assert_eq!(game.app_id.as_deref(), Some("celeste"));
        assert_eq!(game.install_dir, game_dir);
        assert_eq!(game.args, vec!["--fullscreen", "--save-dir /tmp/save"]);
        assert_eq!(chunk.roots.len(), 1);
        assert_eq!(chunk.roots[0].path, home.join("Games"));
        assert_eq!(chunk.roots[0].game_count, 1);
        assert!(chunk
            .warnings
            .iter()
            .any(|warning| warning.contains("old-windows-game.yml")));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn import_library_collects_every_launcher_chunk() {
        let home = temp_dir("all-launchers");
        let itch = home.join("itch/apps");
        make_runnable(
            &itch.join("Glasshouse/Glasshouse.sh"),
            "#!/bin/sh\nexit 0\n",
        );
        let ea = home.join("EA Games");
        make_runnable(&ea.join("It Takes Two/Two.sh"), "#!/bin/sh\nexit 0\n");
        let ubisoft = home.join("Ubisoft/games");
        make_runnable(&ubisoft.join("Anno 1800/Anno.sh"), "#!/bin/sh\nexit 0\n");
        let bnet = home.join("BattleNetLibs");
        write(&bnet.join("StarCraft II/.build.info"), "build");
        make_runnable(&bnet.join("StarCraft II/SC2.sh"), "#!/bin/sh\nexit 0\n");
        let xbox = home.join("XboxGames");
        make_runnable(&xbox.join("Halo/Content/Halo.sh"), "#!/bin/sh\nexit 0\n");
        let lutris_dir = home.join("lutris/games");
        let lutris_game = home.join("Games/Drift");
        make_runnable(&lutris_game.join("Drift.sh"), "#!/bin/sh\nexit 0\n");
        write(
            &lutris_dir.join("drift.yml"),
            &format!(
                "game:\n  exe: {}\n  working_dir: {}\nname: Drift\n",
                lutris_game.join("Drift.sh").display(),
                lutris_game.display()
            ),
        );

        let env = ScanEnv {
            home: Some(home.clone()),
            xdg_config_home: Some(home.join("no-config")),
            xdg_data_home: Some(home.join("no-data")),
            itch_roots: vec![itch],
            ea_roots: vec![ea],
            ubisoft_roots: vec![ubisoft],
            battlenet_roots: vec![bnet],
            xbox_roots: vec![xbox],
            lutris_config_dirs: vec![lutris_dir],
            ..ScanEnv::default()
        };
        let library = import_library(&Config::default(), &env);
        let stores: Vec<Store> = library.games.iter().map(|game| game.store).collect();
        for store in [
            Store::Itch,
            Store::Ea,
            Store::Ubisoft,
            Store::Battlenet,
            Store::Xbox,
            Store::Lutris,
        ] {
            assert!(stores.contains(&store), "missing {store:?} in {stores:?}");
        }
        assert_eq!(library.games.len(), 6, "warnings: {:?}", library.warnings);
        let _ = fs::remove_dir_all(&home);
    }
}
