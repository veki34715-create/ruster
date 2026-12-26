use crate::model::{
    launch_kind_for_executable, Config, Game, LaunchProfile, LaunchRecord, Library, MAX_HISTORY,
};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

pub struct AppState {
    data_dir: PathBuf,
    config: Config,
    library: Library,
}

impl AppState {
    pub fn load(data_dir: PathBuf) -> Self {
        let config_path = data_dir.join("config.json");
        let library_path = data_dir.join("library.json");
        let config: Config = read_json(&config_path).unwrap_or_else(|| {
            if config_path.exists() {
                eprintln!(
                    "ruster: could not read {}; starting with a clean config",
                    config_path.display()
                );
            }
            Config::default()
        });
        let library: Library = read_json(&library_path).unwrap_or_else(|| {
            if library_path.exists() {
                eprintln!(
                    "ruster: could not read {}; starting with an empty index",
                    library_path.display()
                );
            }
            Library::default()
        });
        let mut state = Self {
            data_dir,
            config,
            library,
        };
        state.apply_config_in_place();
        state
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    pub fn config_path(&self) -> PathBuf {
        self.data_dir.join("config.json")
    }

    pub fn library_path(&self) -> PathBuf {
        self.data_dir.join("library.json")
    }

    pub fn hidden_count(&self) -> usize {
        self.config.hidden_ids.len()
    }

    pub fn game(&self, id: &str) -> Option<&Game> {
        self.library.games.iter().find(|game| game.id == id)
    }

    pub fn set_library_from_scan(&mut self, library: Library) -> Result<(), String> {
        self.library = library;
        self.apply_config_in_place();
        self.persist_library()
    }

    pub fn add_custom_root(&mut self, path: &Path) -> Result<PathBuf, String> {
        let trimmed = path.to_path_buf();
        if trimmed.as_os_str().is_empty() {
            return Err("Enter a folder path first.".to_string());
        }
        if !trimmed.is_dir() {
            return Err(format!("Folder not found: {}", trimmed.display()));
        }
        let canonical = trimmed.canonicalize().unwrap_or(trimmed);
        let already_present = self.config.custom_roots.iter().any(|existing| {
            existing == &canonical
                || existing.canonicalize().ok().as_deref() == Some(canonical.as_path())
        });
        if !already_present {
            self.config.custom_roots.push(canonical.clone());
            self.persist_config()?;
        }
        Ok(canonical)
    }

    pub fn clear_hidden(&mut self) -> Result<(), String> {
        if self.config.hidden_ids.is_empty() {
            return Ok(());
        }
        self.config.hidden_ids.clear();
        self.persist_config()
    }

    pub fn profile(&self, id: &str) -> LaunchProfile {
        self.config.profiles.get(id).cloned().unwrap_or_default()
    }

    pub fn set_profile(&mut self, id: &str, profile: LaunchProfile) -> Result<LaunchProfile, String> {
        if self.game(id).is_none() {
            return Err("That game is not in the index. Re-import your libraries.".to_string());
        }
        let cleared = profile.is_empty();
        if cleared {
            self.config.profiles.remove(id);
        } else {
            self.config.profiles.insert(id.to_string(), profile.clone());
        }
        self.persist_config()?;
        Ok(if cleared {
            LaunchProfile::default()
        } else {
            profile
        })
    }

    pub fn history(&self) -> &[LaunchRecord] {
        &self.config.history
    }

    pub fn record_exits(&mut self, exits: Vec<LaunchRecord>) -> Result<(), String> {
        if exits.is_empty() {
            return Ok(());
        }
        self.config.history.extend(exits);
        let overflow = self.config.history.len().saturating_sub(MAX_HISTORY);
        if overflow > 0 {
            self.config.history.drain(0..overflow);
        }
        self.persist_config()
    }

    pub fn set_override(&mut self, id: &str, executable: &Path) -> Result<Game, String> {
        let game = self
            .game(id)
            .cloned()
            .ok_or_else(|| "That game is not in the index. Re-import your libraries.".to_string())?;
        if !executable.is_file() {
            return Err(format!("Executable not found: {}", executable.display()));
        }
        let install_dir = game.install_dir.canonicalize().map_err(|_| {
            format!(
                "The install folder is missing: {}",
                game.install_dir.display()
            )
        })?;
        let target = executable
            .canonicalize()
            .map_err(|err| format!("Could not open the executable: {err}"))?;
        if !path_is_inside(&target, &install_dir) {
            return Err(
                "Choose an executable inside this game's install folder.".to_string(),
            );
        }
        let launch_kind = launch_kind_for_executable(&target);
        self.config
            .overrides
            .insert(id.to_string(), target.clone());
        let mut updated = None;
        for existing in &mut self.library.games {
            if existing.id == id {
                existing.executable = target.clone();
                existing.needs_executable = false;
                existing.launch_kind = launch_kind;
                updated = Some(existing.clone());
            }
        }
        self.persist_config()?;
        self.persist_library()?;
        updated.ok_or_else(|| "That game is no longer in the index.".to_string())
    }

    pub fn hide_game(&mut self, id: &str) -> Result<Game, String> {
        let game = self
            .game(id)
            .cloned()
            .ok_or_else(|| "That game is not in the index.".to_string())?;
        if !self.config.hidden_ids.iter().any(|hidden| hidden == id) {
            self.config.hidden_ids.push(id.to_string());
        }
        self.library.games.retain(|existing| existing.id != id);
        self.persist_config()?;
        self.persist_library()?;
        Ok(game)
    }

    fn apply_config_in_place(&mut self) {
        let hidden = &self.config.hidden_ids;
        self.library
            .games
            .retain(|game| !hidden.iter().any(|id| id == &game.id));
        for game in &mut self.library.games {
            if let Some(overridden) = self.config.overrides.get(&game.id) {
                game.executable = overridden.clone();
                game.needs_executable = false;
                game.launch_kind = launch_kind_for_executable(overridden);
            } else if game.executable.as_os_str().is_empty() {
                game.needs_executable = true;
            }
        }
    }

    fn persist_config(&self) -> Result<(), String> {
        write_json(&self.config_path(), &self.config)
    }

    fn persist_library(&self) -> Result<(), String> {
        write_json(&self.library_path(), &self.library)
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Could not create {}: {err}", parent.display()))?;
    }
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|err| format!("Could not encode {}: {err}", path.display()))?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, bytes).map_err(|err| format!("Could not write {}: {err}", temp.display()))?;
    fs::rename(&temp, path).map_err(|err| format!("Could not save {}: {err}", path.display()))
}

fn path_is_inside(child: &Path, parent: &Path) -> bool {
    #[cfg(windows)]
    {
        let child = child.to_string_lossy().replace('/', "\\").to_lowercase();
        let parent = parent.to_string_lossy().replace('/', "\\").to_lowercase();
        let prefix = if parent.ends_with('\\') {
            parent
        } else {
            format!("{parent}\\")
        };
        child.starts_with(&prefix)
    }
    #[cfg(not(windows))]
    {
        child.starts_with(parent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{game_id, LibraryRoot, Store};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_dir() -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "ruster-store-test-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_game(install: &Path, exe: &Path) -> Game {
        Game {
            id: game_id(Store::Local, &install.to_string_lossy()),
            title: "Fixture Game".into(),
            store: Store::Local,
            app_id: None,
            install_dir: install.to_path_buf(),
            executable: exe.to_path_buf(),
            args: vec![],
            launch_kind: crate::model::LaunchKind::Direct,
            size_bytes: 10,
            source: "test".into(),
            needs_executable: false,
        }
    }

    #[test]
    fn override_requires_executable_inside_install_folder() {
        let dir = temp_dir();
        let install = dir.join("game");
        fs::create_dir_all(&install).unwrap();
        let first = install.join("first.sh");
        let second = install.join("second.sh");
        let outside = dir.join("outside.sh");
        fs::write(&first, b"#!/bin/sh\n").unwrap();
        fs::write(&second, b"#!/bin/sh\n").unwrap();
        fs::write(&outside, b"#!/bin/sh\n").unwrap();

        let game = sample_game(&install, &first);
        let mut library = Library::default();
        library.games.push(game.clone());
        library.roots.push(LibraryRoot {
            store: Store::Local,
            path: install.clone(),
            game_count: 1,
            source: "test".into(),
        });

        let mut state = AppState::load(dir.join("data"));
        state.set_library_from_scan(library).unwrap();

        let err = state.set_override(&game.id, &outside).unwrap_err();
        assert!(err.contains("inside this game's install folder"));

        let updated = state.set_override(&game.id, &second).unwrap();
        assert_eq!(updated.executable, second.canonicalize().unwrap());

        let reloaded = AppState::load(dir.join("data"));
        assert_eq!(
            reloaded.game(&game.id).unwrap().executable,
            second.canonicalize().unwrap()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hidden_games_stay_out_of_the_index_until_restored() {
        let dir = temp_dir();
        let install = dir.join("game");
        fs::create_dir_all(&install).unwrap();
        let exe = install.join("run.sh");
        fs::write(&exe, b"#!/bin/sh\n").unwrap();
        let game = sample_game(&install, &exe);
        let mut library = Library::default();
        library.games.push(game.clone());

        let mut state = AppState::load(dir.join("data"));
        state.set_library_from_scan(library.clone()).unwrap();
        state.hide_game(&game.id).unwrap();
        assert!(state.library().games.is_empty());
        assert_eq!(state.hidden_count(), 1);

        let next_scan = library;
        state.clear_hidden().unwrap();
        state.set_library_from_scan(next_scan).unwrap();
        assert_eq!(state.library().games.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
