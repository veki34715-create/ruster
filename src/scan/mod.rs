pub mod executable;
pub mod folders;
pub mod launchers;
pub mod steam;
pub mod stores;
pub mod vdf;

use crate::model::{unix_now, Game, Library, LibraryRoot};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// Machine locations used by the scanners. Tests build this explicitly so they
/// never touch the real user profile.
#[derive(Clone, Debug, Default)]
pub struct ScanEnv {
    pub home: Option<PathBuf>,
    pub xdg_config_home: Option<PathBuf>,
    pub xdg_data_home: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    pub local_appdata: Option<PathBuf>,
    pub program_data: Option<PathBuf>,
    pub program_files_x86: Option<PathBuf>,
    pub program_files: Option<PathBuf>,
    pub steam_roots: Vec<PathBuf>,
    pub heroic_config_dirs: Vec<PathBuf>,
    pub epic_manifest_dirs: Vec<PathBuf>,
    pub itch_roots: Vec<PathBuf>,
    pub ea_roots: Vec<PathBuf>,
    pub ubisoft_roots: Vec<PathBuf>,
    pub battlenet_roots: Vec<PathBuf>,
    pub xbox_roots: Vec<PathBuf>,
    pub lutris_config_dirs: Vec<PathBuf>,
}

impl ScanEnv {
    pub fn from_system() -> Self {
        let home = env_path("HOME").or_else(|| env_path("USERPROFILE"));
        let xdg_config_home = env_path("XDG_CONFIG_HOME").or_else(|| home.clone().map(|h| h.join(".config")));
        let xdg_data_home = env_path("XDG_DATA_HOME").or_else(|| home.clone().map(|h| h.join(".local/share")));
        let mut steam_roots = Vec::new();
        if let Some(root) = env_path("STEAM_DIR").or_else(|| env_path("STEAM_ROOT")) {
            steam_roots.push(root);
        }
        Self {
            home,
            xdg_config_home,
            xdg_data_home,
            appdata: env_path("APPDATA"),
            local_appdata: env_path("LOCALAPPDATA"),
            program_data: env_path("PROGRAMDATA"),
            program_files_x86: env_path("ProgramFiles(x86)").or_else(|| env_path("PROGRAMFILES(X86)")),
            program_files: env_path("ProgramFiles").or_else(|| env_path("PROGRAMFILES")),
            steam_roots,
            heroic_config_dirs: Vec::new(),
            epic_manifest_dirs: Vec::new(),
            itch_roots: env_paths("ITCH_APPS_DIR"),
            ea_roots: env_paths("EA_GAMES_DIR"),
            ubisoft_roots: env_paths("UBISOFT_GAMES_DIR"),
            battlenet_roots: env_paths("BATTLENET_DIR"),
            xbox_roots: env_paths("XBOX_GAMES_DIR"),
            lutris_config_dirs: env_paths("LUTRIS_GAMES_DIR"),
        }
    }

    pub fn for_home(home: &Path) -> Self {
        Self {
            home: Some(home.to_path_buf()),
            xdg_config_home: Some(home.join(".config")),
            xdg_data_home: Some(home.join(".local/share")),
            ..Self::default()
        }
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn env_paths(name: &str) -> Vec<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default()
}

#[derive(Clone, Debug, Default)]
pub struct ScanChunk {
    pub games: Vec<Game>,
    pub roots: Vec<LibraryRoot>,
    pub warnings: Vec<String>,
}

/// Scans every supported location plus the player's added folders and returns
/// one normalized, de-duplicated library. Hidden games and executable
/// overrides are applied later by `AppState`.
pub fn import_library(config: &crate::model::Config, env: &ScanEnv) -> Library {
    let mut library = Library {
        imported_at: Some(unix_now()),
        ..Library::default()
    };

    let mut chunks = vec![
        steam::scan(env),
        stores::scan_epic(env),
        stores::scan_heroic(env),
        launchers::scan_itch(env),
        launchers::scan_ea(env),
        launchers::scan_ubisoft(env),
        launchers::scan_battlenet(env),
        launchers::scan_xbox(env),
        launchers::scan_lutris(env),
    ];

    for (index, root) in config.custom_roots.iter().enumerate() {
        if root.is_dir() {
            chunks.push(folders::scan_added(root, index));
        } else {
            library.warnings.push(format!(
                "Added folder is no longer available: {}",
                root.display()
            ));
        }
    }

    let mut seen_games = HashSet::new();
    let mut root_index: BTreeMap<(String, String), usize> = BTreeMap::new();

    for chunk in chunks {
        library.warnings.extend(chunk.warnings);
        for mut game in chunk.games {
            let key = game_dedupe_key(&game);
            if seen_games.insert(key) {
                if game.executable.as_os_str().is_empty() {
                    game.needs_executable = true;
                }
                library.games.push(game);
            }
        }
        for root in chunk.roots {
            if root.game_count == 0 {
                continue;
            }
            let key = (root.store.as_str().to_string(), path_key(&root.path));
            if let Some(&existing) = root_index.get(&key) {
                library.roots[existing].game_count += root.game_count;
            } else {
                root_index.insert(key, library.roots.len());
                library.roots.push(root);
            }
        }
    }

    library.games.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    library.roots.sort_by(|a, b| {
        a.store
            .as_str()
            .cmp(b.store.as_str())
            .then_with(|| a.path.cmp(&b.path))
    });
    library.warnings.sort();
    library.warnings.dedup();
    library
}

fn game_dedupe_key(game: &Game) -> String {
    if game.install_dir.as_os_str().is_empty() {
        format!("id:{}", game.id)
    } else {
        format!("dir:{}", path_key(&game.install_dir))
    }
}

pub(crate) fn path_key(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy().to_string();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Config, Store};
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_home(name: &str) -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "ruster-scan-test-{}-{name}-{n}",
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
    fn import_combines_steam_and_added_folders_into_one_library() {
        let home = temp_home("combined");
        let steam = home.join(".steam/steam");
        let steamos = steam.join("steamapps/common/Alpha");
        make_runnable(&steamos.join("run.sh"), "#!/bin/sh\nexit 0\n");
        write(
            &steam.join("steamapps/appmanifest_100.acf"),
            "\"AppState\"\n{\n \"appid\" \"100\"\n \"name\" \"Alpha\"\n \"installdir\" \"Alpha\"\n \"SizeOnDisk\" \"12\"\n}\n",
        );

        let added = home.join("Added");
        let drift = added.join("Beta Drift");
        make_runnable(&drift.join("Beta Drift.sh"), "#!/bin/sh\nexit 0\n");

        let mut config = Config::default();
        config.custom_roots.push(added);
        config.custom_roots.push(home.join("gone"));

        let mut env = ScanEnv::for_home(&home);
        env.xdg_config_home = Some(home.join("no-heroic"));
        let library = import_library(&config, &env);

        assert_eq!(library.games.len(), 2, "warnings: {:?}", library.warnings);
        assert_eq!(library.games[0].title, "Alpha");
        assert_eq!(library.games[0].store, Store::Steam);
        assert_eq!(library.games[1].title, "Beta Drift");
        assert_eq!(library.games[1].store, Store::Local);
        assert_eq!(library.roots.len(), 2);
        assert!(library.roots.iter().any(|root| root.store == Store::Steam && root.game_count == 1));
        assert!(library.roots.iter().any(|root| root.store == Store::Local && root.game_count == 1));
        assert!(library.imported_at.is_some());
        assert!(library.warnings.iter().any(|warning| warning.contains("no longer available")));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn same_title_in_two_libraries_keeps_each_copy_with_its_own_path() {
        let home = temp_home("dupes");
        let steam = home.join(".steam/steam");
        let steam_copy = steam.join("steamapps/common/Portal");
        make_runnable(&steam_copy.join("portal.sh"), "#!/bin/sh\nexit 0\n");
        write(
            &steam.join("steamapps/appmanifest_10.acf"),
            "\"AppState\"\n{\n \"appid\" \"10\"\n \"name\" \"Portal\"\n \"installdir\" \"Portal\"\n \"SizeOnDisk\" \"12\"\n}\n",
        );

        let added = home.join("Other Launcher");
        let local_copy = added.join("Portal");
        make_runnable(&local_copy.join("Portal.sh"), "#!/bin/sh\nexit 0\n");

        let mut config = Config::default();
        config.custom_roots.push(added);
        let mut env = ScanEnv::for_home(&home);
        env.xdg_config_home = Some(home.join("no-heroic"));
        let library = import_library(&config, &env);

        let portals: Vec<_> = library.games.iter().filter(|game| game.title == "Portal").collect();
        assert_eq!(
            portals.len(),
            2,
            "games were: {:?}",
            library
                .games
                .iter()
                .map(|game| (&game.title, &game.id))
                .collect::<Vec<_>>()
        );
        assert_ne!(portals[0].id, portals[1].id);
        assert_ne!(portals[0].install_dir, portals[1].install_dir);
        assert_ne!(portals[0].store, portals[1].store);
        assert_eq!(library.games.len(), 2);
        let _ = fs::remove_dir_all(&home);
    }
}
