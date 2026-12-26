use super::executable;
use super::{path_key, ScanChunk};
use crate::model::{game_id, launch_kind_for_executable, Game, LaunchKind, LibraryRoot, Store};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const SCAFFOLDING: &[&str] = &[
    "steamapps",
    "steam",
    "common",
    "redist",
    "redistributables",
    "_commonredist",
    "support",
    "tools",
    "engine",
    "directx",
    "dotnet",
    "easyanticheat",
    "battleye",
    "crashreportclient",
    "saves",
    "userdata",
    "node_modules",
    "cache",
    "logs",
    "bin",
    "binaries",
    "bin64",
    "x64",
    "x86",
    "win64",
    "win32",
    "linux",
    "linux64",
    "macos",
    "game",
    "build",
    "release",
    "debug",
    "data",
    "content",
    "assets",
    "plugins",
    "shaders",
];

pub fn scan_added(root: &Path, index: usize) -> ScanChunk {
    let mut chunk = ScanChunk::default();
    let root_title = {
        let title = clean_title(root);
        if title.is_empty() {
            format!("Game folder {}", index + 1)
        } else {
            title
        }
    };

    let children = immediate_child_dirs(root);
    let mut candidate_dirs = Vec::with_capacity(children.len() + 1);
    candidate_dirs.push(root.to_path_buf());
    candidate_dirs.extend(children.iter().cloned());

    let mut gog_dirs = HashSet::new();
    let mut games = Vec::new();
    for dir in &candidate_dirs {
        let Some(info_path) = find_gog_info(dir) else {
            continue;
        };
        if gog_dirs.contains(&path_key(dir)) {
            continue;
        }
        match parse_gog_info(dir, &info_path) {
            Some(game) => {
                gog_dirs.insert(path_key(dir));
                games.push(game);
            }
            None => chunk.warnings.push(format!(
                "Skipped unreadable GOG metadata: {}",
                file_label(&info_path)
            )),
        }
    }

    let root_is_gog = gog_dirs.contains(&path_key(root));
    if !root_is_gog {
        let mut child_games: Vec<(PathBuf, String, PathBuf)> = Vec::new();
        let mut seen_children = HashSet::new();
        for child in children {
            if !seen_children.insert(path_key(&child)) {
                continue;
            }
            if gog_dirs.contains(&path_key(&child)) {
                continue;
            }
            let Some(name) = child
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
            else {
                continue;
            };
            if name.starts_with('.') || is_scaffolding(&name) {
                continue;
            }
            let title = {
                let cleaned = clean_title(&child);
                if cleaned.is_empty() {
                    "Game".to_string()
                } else {
                    cleaned
                }
            };
            if let Some(exe) = executable::find_executable(&child, &title) {
                child_games.push((child, title, exe));
            }
        }

        let root_exe = executable::find_executable(root, &root_title);
        if child_games.len() >= 2 {
            for (dir, title, exe) in child_games {
                games.push(local_game(root, dir, title, exe));
            }
        } else if child_games.len() == 1 {
            let (dir, title, exe) = child_games.into_iter().next().unwrap();
            let root_owns_executable = root_exe
                .as_ref()
                .map(|found| !found.starts_with(&dir))
                .unwrap_or(false);
            if root_owns_executable {
                games.push(local_game(
                    root,
                    root.to_path_buf(),
                    root_title,
                    root_exe.unwrap(),
                ));
            } else {
                games.push(local_game(root, dir, title, exe));
            }
        } else if let Some(exe) = root_exe {
            games.push(local_game(root, root.to_path_buf(), root_title, exe));
        } else if games.is_empty() {
            chunk.warnings.push(format!(
                "No launchable games were found in {}. Pick the folder that contains the game's executable.",
                root.display()
            ));
        }
    }

    if !games.is_empty() {
        chunk.roots.push(LibraryRoot {
            store: Store::Local,
            path: root.to_path_buf(),
            game_count: games.len(),
            source: "Added folder".to_string(),
        });
    }
    chunk.games = games;
    chunk
}

fn local_game(root: &Path, game_dir: PathBuf, title: String, exe: PathBuf) -> Game {
    let id = game_id(Store::Local, &path_key(&game_dir));
    let launch_kind = launch_kind_for_executable(&exe);
    let size_bytes = executable::dir_size(&game_dir);
    Game {
        id,
        title,
        store: Store::Local,
        app_id: None,
        install_dir: game_dir,
        executable: exe,
        args: Vec::new(),
        launch_kind,
        size_bytes,
        source: format!("Added folder: {}", root.display()),
        needs_executable: false,
    }
}

fn immediate_child_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return dirs;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            dirs.push(path);
        }
    }
    dirs.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    dirs
}

fn find_gog_info(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut matches = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if lower.starts_with("goggame-") && lower.ends_with(".info") {
            matches.push(path);
        }
    }
    matches.sort();
    matches.into_iter().next()
}

fn parse_gog_info(dir: &Path, info_path: &Path) -> Option<Game> {
    let bytes = fs::read(info_path).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    if !value.is_object() {
        return None;
    }

    let fallback_title = {
        let cleaned = clean_title(dir);
        if cleaned.is_empty() {
            "GOG Game".to_string()
        } else {
            cleaned
        }
    };
    let title = text_field(&value, &["name"]).unwrap_or(fallback_title.clone());

    let info_stem = info_path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let app_key = text_field(&value, &["gameId", "rootGameId"])
        .or_else(|| {
            if info_stem.trim().is_empty() {
                None
            } else {
                Some(info_stem)
            }
        })
        .unwrap_or_else(|| title.clone());

    let mut primary_tasks = Vec::new();
    let mut all_tasks = Vec::new();
    if let Some(tasks) = value.get("playTasks").and_then(Value::as_array) {
        for task in tasks {
            let Some(raw_path) = text_field(task, &["path"]) else {
                continue;
            };
            let candidate = resolve_in_dir(dir, &raw_path);
            if !candidate.is_file() {
                continue;
            }
            let is_primary = task
                .get("isPrimary")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if is_primary {
                primary_tasks.push(candidate.clone());
            }
            all_tasks.push(candidate);
        }
    }

    let mut exe = primary_tasks
        .into_iter()
        .next()
        .or_else(|| all_tasks.into_iter().next());
    if exe.is_none() {
        exe = executable::find_executable(dir, &title);
    }
    let exe = exe.unwrap_or_default();
    let needs_executable = exe.as_os_str().is_empty();
    let launch_kind = if needs_executable {
        LaunchKind::Direct
    } else {
        launch_kind_for_executable(&exe)
    };

    Some(Game {
        id: game_id(Store::Gog, &app_key),
        title,
        store: Store::Gog,
        app_id: Some(app_key),
        install_dir: dir.to_path_buf(),
        executable: exe,
        args: Vec::new(),
        launch_kind,
        size_bytes: executable::dir_size(dir),
        source: info_path.display().to_string(),
        needs_executable,
    })
}

fn clean_title(path: &Path) -> String {
    let raw = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    raw.replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_scaffolding(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SCAFFOLDING.iter().any(|item| *item == lower)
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

fn resolve_in_dir(base: &Path, raw: &str) -> PathBuf {
    let candidate = Path::new(raw);
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        base.join(candidate)
    }
}

fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{game_id, Store};
    use crate::scan::path_key;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ruster-scan-folders-{}-{name}", std::process::id()));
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
    fn single_game_folder_at_root_is_one_local_game() {
        let base = temp_dir("single");
        let root = base.join("Solo Game");
        let exe = root.join("Solo Game.exe");
        write_file(&exe, b"MZfake");

        let chunk = scan_added(&root, 0);

        assert_eq!(chunk.games.len(), 1);
        let game = &chunk.games[0];
        assert_eq!(game.store, Store::Local);
        assert_eq!(game.id, game_id(Store::Local, &path_key(&root)));
        assert_eq!(game.title, "Solo Game");
        assert_eq!(game.app_id, None);
        assert_eq!(game.install_dir, root);
        assert_eq!(game.executable, exe);
        assert_eq!(game.launch_kind, launch_kind_for_executable(&exe));
        assert_eq!(game.source, format!("Added folder: {}", root.display()));
        assert!(!game.needs_executable);
        assert!(game.size_bytes > 0);

        assert_eq!(chunk.roots.len(), 1);
        let library_root = &chunk.roots[0];
        assert_eq!(library_root.store, Store::Local);
        assert_eq!(library_root.path, root);
        assert_eq!(library_root.game_count, 1);
        assert_eq!(library_root.source, "Added folder");
        assert!(chunk.warnings.is_empty());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn parent_folder_with_two_child_games_emits_both_children() {
        let base = temp_dir("two-children");
        let root = base.join("Collection");
        let exe_one = root.join("Game One").join("Game One.exe");
        let exe_two = root.join("Game Two").join("Game Two.exe");
        write_file(&exe_one, b"MZfake");
        write_file(&exe_two, b"MZfake");

        let chunk = scan_added(&root, 0);

        assert_eq!(chunk.games.len(), 2);
        let first = chunk
            .games
            .iter()
            .find(|game| game.title == "Game One")
            .unwrap();
        assert_eq!(first.store, Store::Local);
        assert_eq!(first.install_dir, root.join("Game One"));
        assert_eq!(first.executable, exe_one);
        assert_eq!(
            first.id,
            game_id(Store::Local, &path_key(&root.join("Game One")))
        );
        assert_eq!(first.source, format!("Added folder: {}", root.display()));
        let second = chunk
            .games
            .iter()
            .find(|game| game.title == "Game Two")
            .unwrap();
        assert_eq!(second.install_dir, root.join("Game Two"));
        assert_eq!(second.executable, exe_two);

        assert_eq!(chunk.roots.len(), 1);
        assert_eq!(chunk.roots[0].path, root);
        assert_eq!(chunk.roots[0].game_count, 2);
        assert!(chunk.warnings.is_empty());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn gog_info_primary_play_task_becomes_one_gog_game() {
        let base = temp_dir("gog-info");
        let root = base.join("Witcher");
        let secondary = root.join("bin").join("x64").join("witcher3.exe");
        let primary = root.join("bin").join("x64").join("Witcher3.exe");
        write_file(&secondary, b"MZfake");
        write_file(&primary, b"MZfake");
        let info = root.join("goggame-123.info");
        let info_json = serde_json::json!({
            "name": "The Witcher 3",
            "gameId": "1207664643",
            "playTasks": [
                {"path": "bin/x64/witcher3.exe", "isPrimary": false, "type": "FileTask"},
                {"path": "bin/x64/Witcher3.exe", "isPrimary": true, "type": "FileTask"}
            ]
        });
        write_file(&info, serde_json::to_string(&info_json).unwrap().as_bytes());

        let chunk = scan_added(&root, 0);

        assert_eq!(chunk.games.len(), 1);
        let game = &chunk.games[0];
        assert_eq!(game.store, Store::Gog);
        assert_eq!(game.id, game_id(Store::Gog, "1207664643"));
        assert_eq!(game.app_id.as_deref(), Some("1207664643"));
        assert_eq!(game.title, "The Witcher 3");
        assert_eq!(game.install_dir, root);
        assert_eq!(game.executable, primary);
        assert_eq!(game.launch_kind, launch_kind_for_executable(&primary));
        assert_eq!(game.source, info.display().to_string());
        assert!(!game.needs_executable);
        assert!(game.size_bytes > 0);

        assert_eq!(chunk.roots.len(), 1);
        assert_eq!(chunk.roots[0].store, Store::Local);
        assert_eq!(chunk.roots[0].path, root);
        assert_eq!(chunk.roots[0].game_count, 1);
        assert_eq!(chunk.roots[0].source, "Added folder");
        assert!(chunk.warnings.is_empty());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn empty_folder_emits_no_games_and_warns() {
        let base = temp_dir("empty");
        let root = base.join("Nothing Here");
        fs::create_dir_all(&root).unwrap();

        let chunk = scan_added(&root, 0);

        assert!(chunk.games.is_empty());
        assert!(chunk.roots.is_empty());
        assert_eq!(chunk.warnings.len(), 1);
        assert_eq!(
            chunk.warnings[0],
            format!(
                "No launchable games were found in {}. Pick the folder that contains the game's executable.",
                root.display()
            )
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn steamapps_scaffolding_is_not_treated_as_game_folders() {
        let base = temp_dir("steamapps");
        let root = base.join("Library");
        let game_exe = root
            .join("steamapps")
            .join("common")
            .join("Game")
            .join("Game.exe");
        write_file(&game_exe, b"MZfake");

        let chunk = scan_added(&root, 0);

        // Scaffolding directories (steamapps, common) are skipped as child
        // games. The added root itself is still offered to find_executable, so
        // the result is either no games plus the "No launchable games" warning,
        // or a single game attributed to the added root if the executable
        // search reaches the real Game.exe. No game is ever attributed to a
        // scaffolding folder.
        for game in &chunk.games {
            assert_eq!(game.install_dir, root);
            assert_eq!(game.store, Store::Local);
        }
        if chunk.games.is_empty() {
            assert!(chunk.roots.is_empty());
            assert!(chunk
                .warnings
                .iter()
                .any(|warning| warning.contains("No launchable games were found")));
        } else {
            assert_eq!(chunk.games.len(), 1);
            assert!(chunk.games[0].executable.ends_with("Game.exe"));
            assert_eq!(chunk.roots.len(), 1);
            assert_eq!(chunk.roots[0].game_count, 1);
        }

        let _ = fs::remove_dir_all(&base);
    }
}
