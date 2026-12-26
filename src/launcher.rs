use crate::model::{unix_now, Game, LaunchKind, LaunchProfile, LaunchRecord, RunningGame};
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

#[derive(Clone, Debug, Default)]
pub struct LaunchEnv {
    pub proton_path: Option<PathBuf>,
    pub steam_roots: Vec<PathBuf>,
    pub compat_data_root: Option<PathBuf>,
}

impl LaunchEnv {
    pub fn from_system(data_dir: &Path) -> Self {
        let mut steam_roots = Vec::new();
        let mut push_if_dir = |candidate: PathBuf| {
            if candidate.is_dir() && !steam_roots.contains(&candidate) {
                steam_roots.push(candidate);
            }
        };
        if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
            let home = PathBuf::from(home);
            push_if_dir(home.join(".steam/steam"));
            push_if_dir(home.join(".steam/root"));
            push_if_dir(home.join(".local/share/Steam"));
            push_if_dir(
                home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
            );
        }
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
            push_if_dir(PathBuf::from(xdg).join("Steam"));
        }
        Self {
            proton_path: None,
            steam_roots,
            compat_data_root: Some(data_dir.join("compatdata")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchError {
    pub code: &'static str,
    pub message: String,
}

impl LaunchError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LaunchError {}

struct RunningEntry {
    child: Child,
    info: RunningGame,
}

pub struct Launcher {
    env: LaunchEnv,
    children: HashMap<String, RunningEntry>,
    exits: Vec<LaunchRecord>,
}

impl Launcher {
    pub fn new(env: LaunchEnv) -> Self {
        Self {
            env,
            children: HashMap::new(),
            exits: Vec::new(),
        }
    }

    pub fn take_exits(&mut self) -> Vec<LaunchRecord> {
        std::mem::take(&mut self.exits)
    }

    pub fn launch(&mut self, game: &Game, profile: &LaunchProfile) -> Result<RunningGame, LaunchError> {
        self.refresh();
        if self.children.contains_key(&game.id) {
            return Err(LaunchError::new(
                "already_running",
                format!("{} is already running.", game.title),
            ));
        }

        if !game.has_executable() {
            return Err(LaunchError::new(
                "missing_executable",
                format!(
                    "No executable is set for {}. Choose the game's executable, then launch again.",
                    game.title
                ),
            ));
        }
        if !game.executable.is_file() {
            return Err(missing_executable(game));
        }
        if !game.install_dir.is_dir() {
            return Err(LaunchError::new(
                "install_missing",
                format!(
                    "The install folder for {} was not found at {}. The game may have moved; choose it again or re-import your libraries.",
                    game.title,
                    game.install_dir.display()
                ),
            ));
        }

        let command = match game.launch_kind {
            LaunchKind::Direct => self.build_direct_command(game, profile)?,
            LaunchKind::Proton => self.build_proton_command(game, profile)?,
        };

        let mut command = command;
        let mut child = command.spawn().map_err(|err| spawn_error(game, &err))?;
        let started_at = unix_now();
        let pid = child.id();
        let mut info = RunningGame {
            game_id: game.id.clone(),
            title: game.title.clone(),
            pid,
            executable: game.executable.clone(),
            started_at,
            running: true,
        };

        match child.try_wait() {
            Ok(Some(status)) => {
                self.exits.push(exit_record(&info, status.code(), status.success()));
                if status.success() {
                    info.running = false;
                    return Ok(info);
                }
                return Err(LaunchError::new(
                    "exited_immediately",
                    format!("{} exited immediately with status {}.", game.title, status),
                ));
            }
            Ok(None) => {}
            Err(err) => {
                return Err(LaunchError::new(
                    "spawn_failed",
                    format!("Could not check on {}: {err}", game.title),
                ));
            }
        }

        self.children.insert(
            game.id.clone(),
            RunningEntry {
                child,
                info: info.clone(),
            },
        );
        Ok(info)
    }

    pub fn refresh(&mut self) -> Vec<RunningGame> {
        let finished: Vec<(String, Option<i32>, bool)> = self
            .children
            .iter_mut()
            .filter_map(|(id, entry)| match entry.child.try_wait() {
                Ok(Some(status)) => Some((id.clone(), status.code(), status.success())),
                Err(_) => Some((id.clone(), None, false)),
                Ok(None) => None,
            })
            .collect();
        for (id, exit_code, success) in finished {
            if let Some(entry) = self.children.remove(&id) {
                self.exits.push(exit_record(&entry.info, exit_code, success));
            }
        }
        let mut active: Vec<RunningGame> = self
            .children
            .values()
            .map(|entry| {
                let mut info = entry.info.clone();
                info.running = true;
                info
            })
            .collect();
        active.sort_by(|a, b| {
            a.started_at
                .cmp(&b.started_at)
                .then_with(|| a.title.cmp(&b.title))
        });
        active
    }

    pub fn running(&mut self) -> Vec<RunningGame> {
        self.refresh()
    }

    fn build_direct_command(&self, game: &Game, profile: &LaunchProfile) -> Result<Command, LaunchError> {
        #[cfg(unix)]
        {
            let is_exe = game
                .executable
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("exe"))
                .unwrap_or(false);
            if !is_exe && !has_any_execute_bit(&game.executable) {
                return Err(LaunchError::new(
                    "not_executable",
                    format!(
                        "The executable for {} is not executable. Run `chmod +x {}` and try again.",
                        game.title,
                        game.executable.display()
                    ),
                ));
            }
        }
        let workdir = working_dir_for(game, profile)?;
        let mut command = Command::new(&game.executable);
        command
            .args(&game.args)
            .args(&profile.args)
            .current_dir(workdir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (key, value) in &profile.env {
            command.env(key, value);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        Ok(command)
    }

    fn build_proton_command(&self, game: &Game, profile: &LaunchProfile) -> Result<Command, LaunchError> {
        let workdir = working_dir_for(game, profile)?;
        let (proton, proton_root) = match profile.proton.as_deref() {
            Some(path) if path.is_file() => (
                path.to_path_buf(),
                root_for_proton(path).or_else(|| self.env.steam_roots.first().cloned()),
            ),
            Some(path) => {
                return Err(LaunchError::new(
                    "proton_missing",
                    format!(
                        "The Proton runtime set for {} was not found at {}. Update the launch options or clear the Proton path.",
                        game.title,
                        path.display()
                    ),
                ));
            }
            None => self.find_proton().ok_or_else(|| {
                LaunchError::new(
                    "proton_missing",
                    "Proton is required to run Windows games on Linux, but no Proton runtime was found. Install Proton in Steam (it is only used as a runtime) or choose a native game executable.",
                )
            })?,
        };

        let compat_base = self
            .env
            .compat_data_root
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("ruster-compat"));
        let compat_data_path = compat_base.join(&game.id);
        fs::create_dir_all(&compat_data_path).map_err(|err| {
            LaunchError::new(
                "spawn_failed",
                format!(
                    "Could not create the Proton prefix at {}: {err}",
                    compat_data_path.display()
                ),
            )
        })?;

        let client_install_path = proton_root
            .or_else(|| self.env.steam_roots.first().cloned())
            .or_else(|| proton.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));

        let mut command = Command::new(&proton);
        command
            .arg("run")
            .arg(&game.executable)
            .args(&game.args)
            .args(&profile.args)
            .current_dir(workdir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .env("STEAM_COMPAT_DATA_PATH", &compat_data_path)
            .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &client_install_path);
        if let Some(app_id) = game.app_id.as_deref().filter(|id| !id.is_empty()) {
            command.env("SteamAppId", app_id);
            command.env("SteamGameId", app_id);
        }
        for (key, value) in &profile.env {
            command.env(key, value);
        }
        Ok(command)
    }

    fn find_proton(&self) -> Option<(PathBuf, Option<PathBuf>)> {
        if let Some(path) = self.env.proton_path.as_ref() {
            if path.is_file() {
                let root = self
                    .env
                    .steam_roots
                    .first()
                    .cloned()
                    .or_else(|| root_for_proton(path));
                return Some((path.clone(), root));
            }
        }

        let mut roots: Vec<PathBuf> = Vec::new();
        for root in &self.env.steam_roots {
            if !roots.contains(root) {
                roots.push(root.clone());
            }
        }
        if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
            for extra in [
                PathBuf::from(&home).join(".steam/root"),
                PathBuf::from(&home).join(".local/share/Steam"),
            ] {
                if extra.is_dir() && !roots.contains(&extra) {
                    roots.push(extra);
                }
            }
        }

        let mut candidates: Vec<(PathBuf, PathBuf)> = Vec::new();
        for root in &roots {
            collect_proton_candidates(root, &mut candidates);
        }

        let pick = |list: &[(PathBuf, PathBuf)]| -> Option<(PathBuf, Option<PathBuf>)> {
            list.first().map(|(proton, root)| (proton.clone(), Some(root.clone())))
        };

        candidates.sort_by(|a, b| a.0.cmp(&b.0));
        candidates.dedup_by(|a, b| a.0 == b.0);

        let mut executable_non_empty: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut any: Vec<(PathBuf, PathBuf)> = Vec::new();
        for (proton, root) in candidates {
            if proton.is_file() {
                if is_executable_non_empty(&proton) {
                    executable_non_empty.push((proton.clone(), root.clone()));
                }
                any.push((proton, root));
            }
        }
        pick(&executable_non_empty).or_else(|| pick(&any))
    }
}

fn working_dir_for<'a>(game: &'a Game, profile: &'a LaunchProfile) -> Result<&'a Path, LaunchError> {
    match profile.working_dir.as_deref() {
        Some(dir) => {
            if dir.is_dir() {
                Ok(dir)
            } else {
                Err(LaunchError::new(
                    "working_dir_missing",
                    format!(
                        "The working folder set for {} was not found at {}. Update the launch options or clear the working folder.",
                        game.title,
                        dir.display()
                    ),
                ))
            }
        }
        None => Ok(game.install_dir.as_path()),
    }
}

fn exit_record(info: &RunningGame, exit_code: Option<i32>, success: bool) -> LaunchRecord {
    LaunchRecord {
        game_id: info.game_id.clone(),
        title: info.title.clone(),
        pid: info.pid,
        started_at: info.started_at,
        ended_at: unix_now(),
        exit_code,
        success,
    }
}

fn collect_proton_candidates(root: &Path, out: &mut Vec<(PathBuf, PathBuf)>) {
    let common = root.join("steamapps/common");
    if let Ok(entries) = fs::read_dir(&common) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().starts_with("Proton") {
                continue;
            }
            let proton = entry.path().join("proton");
            if proton.is_file() {
                out.push((proton, root.to_path_buf()));
            }
        }
    }
    let tools = root.join("compatibilitytools.d");
    if let Ok(entries) = fs::read_dir(&tools) {
        for entry in entries.flatten() {
            let proton = entry.path().join("proton");
            if proton.is_file() {
                out.push((proton, root.to_path_buf()));
            }
        }
    }
}

fn root_for_proton(proton: &Path) -> Option<PathBuf> {
    let parent = proton.parent()?;
    if parent.file_name().and_then(|name| name.to_str()) == Some("common")
        && parent.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) == Some("steamapps")
    {
        return parent.parent().and_then(|p| p.parent()).map(Path::to_path_buf);
    }
    if parent.file_name().and_then(|name| name.to_str()) == Some("compatibilitytools.d") {
        return parent.parent().map(Path::to_path_buf);
    }
    Some(parent.to_path_buf())
}

fn missing_executable(game: &Game) -> LaunchError {
    LaunchError::new(
        "missing_executable",
        format!(
            "The executable for {} was not found at {}. The game may have moved; choose it again or re-import your libraries.",
            game.title,
            game.executable.display()
        ),
    )
}

fn spawn_error(game: &Game, err: &std::io::Error) -> LaunchError {
    match err.kind() {
        std::io::ErrorKind::PermissionDenied => LaunchError::new(
            "not_executable",
            format!(
                "Could not start {}: permission denied. Run `chmod +x {}` and try again.",
                game.title,
                game.executable.display()
            ),
        ),
        std::io::ErrorKind::NotFound => missing_executable(game),
        _ => LaunchError::new(
            "spawn_failed",
            format!("Could not start {}: {err}", game.title),
        ),
    }
}

#[cfg(unix)]
fn has_any_execute_bit(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|meta| meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

fn is_executable_non_empty(path: &Path) -> bool {
    let non_empty = fs::metadata(path).map(|meta| meta.len() > 0).unwrap_or(false);
    if !non_empty {
        return false;
    }
    #[cfg(unix)]
    {
        has_any_execute_bit(path)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LaunchKind, Store};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "ruster-launcher-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn game_for(id: &str, install: &Path, exe: &Path, kind: LaunchKind) -> Game {
        Game {
            id: id.to_string(),
            title: "Fixture Game".into(),
            store: Store::Local,
            app_id: None,
            install_dir: install.to_path_buf(),
            executable: exe.to_path_buf(),
            args: vec![],
            launch_kind: kind,
            size_bytes: 0,
            source: "test".into(),
            needs_executable: false,
        }
    }

    fn wait_for_file(path: &Path, timeout: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if path.is_file() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        path.is_file()
    }

    fn wait_until_not_running(launcher: &mut Launcher, timeout: Duration) {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if launcher.running().is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    #[cfg(unix)]
    #[test]
    fn direct_launch_tracks_process_and_blocks_duplicate() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("direct");
        let install = dir.join("game");
        fs::create_dir_all(&install).unwrap();
        let marker = dir.join("started.marker");
        let script = install.join("run.sh");
        let body = format!(
            "#!/bin/sh\nprintf started > '{}'\nsleep 1\n",
            marker.display()
        );
        fs::write(&script, body).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let game = game_for("local-direct", &install, &script, LaunchKind::Direct);
        let mut launcher = Launcher::new(LaunchEnv::default());

        let running = launcher.launch(&game, &LaunchProfile::default()).unwrap();
        assert!(running.running);
        assert!(running.pid > 0);
        assert_eq!(running.game_id, game.id);

        assert!(
            wait_for_file(&marker, Duration::from_secs(10)),
            "launch script did not write its marker in time"
        );

        let active = launcher.running();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].game_id, game.id);
        assert!(active[0].running);

        let err = launcher.launch(&game, &LaunchProfile::default()).unwrap_err();
        assert_eq!(err.code, "already_running");
        assert_eq!(err.message, "Fixture Game is already running.");

        wait_until_not_running(&mut launcher, Duration::from_secs(10));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_and_empty_executable_are_rejected() {
        let dir = temp_dir("missing");
        let install = dir.join("game");
        fs::create_dir_all(&install).unwrap();
        let missing = install.join("does-not-exist");

        let mut launcher = Launcher::new(LaunchEnv::default());
        let game = game_for("local-missing", &install, &missing, LaunchKind::Direct);
        let err = launcher.launch(&game, &LaunchProfile::default()).unwrap_err();
        assert_eq!(err.code, "missing_executable");
        assert!(err.message.contains("was not found at"));

        let no_exe = game_for("local-noexe", &install, Path::new(""), LaunchKind::Direct);
        let err = launcher.launch(&no_exe, &LaunchProfile::default()).unwrap_err();
        assert_eq!(err.code, "missing_executable");
        assert!(err.message.contains("No executable is set"));

        let mut needs = game.clone();
        needs.id = "local-needs".into();
        needs.needs_executable = true;
        let err = launcher.launch(&needs, &LaunchProfile::default()).unwrap_err();
        assert_eq!(err.code, "missing_executable");
        assert!(err.message.contains("No executable is set"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn non_executable_unix_file_is_rejected() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("nonexec");
        let install = dir.join("game");
        fs::create_dir_all(&install).unwrap();
        let script = install.join("run.sh");
        fs::write(&script, b"#!/bin/sh\necho hi\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o644)).unwrap();

        let game = game_for("local-nonexec", &install, &script, LaunchKind::Direct);
        let mut launcher = Launcher::new(LaunchEnv::default());
        let err = launcher.launch(&game, &LaunchProfile::default()).unwrap_err();
        assert_eq!(err.code, "not_executable");
        assert!(err.message.contains("chmod +x"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn proton_launch_runs_exe_with_compat_env() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("proton");
        let install = dir.join("game");
        fs::create_dir_all(&install).unwrap();
        let exe = install.join("Game.exe");
        fs::write(&exe, b"MZfake-pe").unwrap();

        let marker = dir.join("proton.marker");
        let proton = dir.join("fake-proton");
        let body = format!(
            "#!/bin/sh\n{{\nprintf 'args:%s\\n' \"$*\"\nprintf 'data:%s\\n' \"$STEAM_COMPAT_DATA_PATH\"\nprintf 'client:%s\\n' \"$STEAM_COMPAT_CLIENT_INSTALL_PATH\"\nprintf 'app:%s\\n' \"$SteamAppId\"\nprintf 'game:%s\\n' \"$SteamGameId\"\n}} > '{}'\nsleep 1\n",
            marker.display()
        );
        fs::write(&proton, body).unwrap();
        fs::set_permissions(&proton, fs::Permissions::from_mode(0o755)).unwrap();

        let compat_root = dir.join("compat");
        let mut game = game_for("steam-123", &install, &exe, LaunchKind::Proton);
        game.app_id = Some("620".into());
        game.args = vec!["-novid".into()];

        let env = LaunchEnv {
            proton_path: Some(proton.clone()),
            steam_roots: vec![],
            compat_data_root: Some(compat_root.clone()),
        };
        let mut launcher = Launcher::new(env);
        let running = launcher.launch(&game, &LaunchProfile::default()).unwrap();
        assert!(running.running);
        assert!(running.pid > 0);

        assert!(
            wait_for_file(&marker, Duration::from_secs(10)),
            "fake proton did not write its marker in time"
        );
        let contents = fs::read_to_string(&marker).unwrap();

        let expected_args = format!("args:run {} -novid", exe.display());
        assert!(contents.contains(&expected_args), "marker was:\n{contents}");
        let expected_compat = compat_root.join(&game.id);
        assert!(
            contents.contains(&format!("data:{}", expected_compat.display())),
            "marker was:\n{contents}"
        );
        assert!(expected_compat.is_dir(), "compat data path was not created");
        assert!(
            contents.contains(&format!("client:{}", dir.display())),
            "marker was:\n{contents}"
        );
        assert!(contents.contains("app:620"), "marker was:\n{contents}");
        assert!(contents.contains("game:620"), "marker was:\n{contents}");

        wait_until_not_running(&mut launcher, Duration::from_secs(10));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn direct_profile_adds_args_env_and_working_dir() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("profile");
        let install = dir.join("game");
        let alt = dir.join("alt-workdir");
        fs::create_dir_all(&install).unwrap();
        fs::create_dir_all(&alt).unwrap();
        let marker = dir.join("profile.marker");
        let script = install.join("run.sh");
        let body = format!(
            "#!/bin/sh\n{{\nprintf 'args:%s\\n' \"$*\"\nprintf 'greeting:%s\\n' \"$RUSTER_TEST_GREETING\"\nprintf 'pwd:%s\\n' \"$PWD\"\n}} > '{}'\nsleep 1\n",
            marker.display()
        );
        fs::write(&script, body).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let game = game_for("local-profile", &install, &script, LaunchKind::Direct);
        let mut profile = LaunchProfile::default();
        profile.args = vec!["--level".into(), "harbor lights".into()];
        profile
            .env
            .insert("RUSTER_TEST_GREETING".into(), "hello".into());
        profile.working_dir = Some(alt.clone());

        let mut launcher = Launcher::new(LaunchEnv::default());
        launcher.launch(&game, &profile).unwrap();
        assert!(
            wait_for_file(&marker, Duration::from_secs(10)),
            "profile launch did not write its marker in time"
        );
        let contents = fs::read_to_string(&marker).unwrap();
        assert!(
            contents.contains("args:--level harbor lights"),
            "marker was:\n{contents}"
        );
        assert!(contents.contains("greeting:hello"), "marker was:\n{contents}");
        assert!(
            contents.contains(&format!("pwd:{}", alt.display())),
            "marker was:\n{contents}"
        );

        wait_until_not_running(&mut launcher, Duration::from_secs(10));
        let exits = launcher.take_exits();
        assert_eq!(exits.len(), 1);
        assert_eq!(exits[0].game_id, "local-profile");
        assert_eq!(exits[0].title, "Fixture Game");
        assert_eq!(exits[0].exit_code, Some(0));
        assert!(exits[0].success);
        assert!(exits[0].ended_at >= exits[0].started_at);
        assert!(exits[0].pid > 0);
        assert!(launcher.take_exits().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_working_dir_and_proton_override_are_rejected() {
        let dir = temp_dir("badprofile");
        let install = dir.join("game");
        fs::create_dir_all(&install).unwrap();
        let script = install.join("run.sh");
        fs::write(&script, b"#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let game = game_for("local-badprofile", &install, &script, LaunchKind::Direct);
        let mut launcher = Launcher::new(LaunchEnv::default());
        let mut profile = LaunchProfile::default();
        profile.working_dir = Some(install.join("missing-folder"));
        let err = launcher.launch(&game, &profile).unwrap_err();
        assert_eq!(err.code, "working_dir_missing");
        assert!(err.message.contains("was not found at"));
        assert!(launcher.take_exits().is_empty());

        let exe = install.join("Game.exe");
        fs::write(&exe, b"MZfake").unwrap();
        let mut proton_game = game_for("steam-proton-bad", &install, &exe, LaunchKind::Proton);
        proton_game.app_id = Some("620".into());
        let mut launcher = Launcher::new(LaunchEnv::default());
        let mut proton_profile = LaunchProfile::default();
        proton_profile.proton = Some(dir.join("no-such-proton"));
        let err = launcher.launch(&proton_game, &proton_profile).unwrap_err();
        assert_eq!(err.code, "proton_missing");
        assert!(
            err.message.contains("Proton runtime set for"),
            "message was: {}",
            err.message
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
