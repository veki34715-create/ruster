use crate::launcher::{LaunchEnv, Launcher};
use crate::model::{Config, Game, LaunchProfile, LibraryRoot, Store};
use crate::runtime;
use crate::scan::{self, ScanEnv};
use crate::store::AppState;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_BODY_BYTES: usize = 64 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(5);

const INDEX_HTML: &str = include_str!("../web/index.html");
const STYLES_CSS: &str = include_str!("../web/styles.css");
const APP_JS: &str = include_str!("../web/app.js");
const FAVICON_SVG: &str = include_str!("../web/favicon.svg");
const INTER_FONT: &[u8] = include_bytes!("../web/assets/inter-latin-wght-normal.woff2");

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'";

pub struct CoreState {
    pub app: AppState,
    pub launcher: Launcher,
    pub scan_env: ScanEnv,
    pub started_at: Instant,
}

impl CoreState {
    pub fn load(data_dir: PathBuf, scan_env: ScanEnv) -> Self {
        Self {
            app: AppState::load(data_dir.clone()),
            launcher: Launcher::new(LaunchEnv::from_system(&data_dir)),
            scan_env,
            started_at: Instant::now(),
        }
    }
}

pub struct ServerHandle {
    addr: SocketAddr,
    url: String,
}

impl ServerHandle {
    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }
}

pub fn start(port: u16, state: Arc<Mutex<CoreState>>) -> io::Result<ServerHandle> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let addr = listener.local_addr()?;
    let url = format!("http://127.0.0.1:{}", addr.port());
    std::thread::Builder::new()
        .name("ruster-http".to_string())
        .spawn(move || {
            loop {
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        let state = Arc::clone(&state);
                        let _ = std::thread::Builder::new()
                            .name("ruster-http-conn".to_string())
                            .spawn(move || handle_connection(stream, &state));
                    }
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        })?;
    Ok(ServerHandle { addr, url })
}

fn handle_connection(mut stream: TcpStream, state: &Arc<Mutex<CoreState>>) {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        process_request(&mut stream, state);
    }));
    if outcome.is_err() {
        let response = error_response(
            500,
            "internal_error",
            "Something went wrong on the local server.",
        );
        let _ = write_response(&mut stream, &response, false);
    }
}

fn process_request(stream: &mut TcpStream, state: &Arc<Mutex<CoreState>>) {
    let request = match Request::read(stream) {
        Ok(Some(request)) => request,
        Ok(None) => return,
        Err(failure) => {
            let _ = write_response(stream, &error_response(failure.0, failure.1, failure.2), false);
            return;
        }
    };

    let head_only = request.method == "HEAD";

    let host = request.header("host").unwrap_or("");
    if !host_allowed(host) {
        let response = error_response(
            403,
            "forbidden",
            "This server only accepts requests addressed to this computer.",
        );
        let _ = write_response(stream, &response, head_only);
        return;
    }

    let method = request.method.as_str();
    if method != "GET" && method != "HEAD" && method != "POST" {
        let response = error_response(405, "method_not_allowed", "Use GET or POST.");
        let _ = write_response(stream, &response, head_only);
        return;
    }

    if method == "POST" {
        let content_type = request.header("content-type").unwrap_or("");
        if !content_type.to_ascii_lowercase().starts_with("application/json") {
            let response = error_response(
                415,
                "unsupported_media_type",
                "Send the request body as application/json.",
            );
            let _ = write_response(stream, &response, false);
            return;
        }
        if let Some(origin) = request.header("origin") {
            if !origin_allowed(origin) {
                let response = error_response(
                    403,
                    "forbidden",
                    "This server only accepts requests from its own page.",
                );
                let _ = write_response(stream, &response, false);
                return;
            }
        }
    }

    let response = route(&request, state);
    let _ = write_response(stream, &response, head_only);
}

fn route(request: &Request, state: &Arc<Mutex<CoreState>>) -> Response {
    let path = request.target.split(['?', '#']).next().unwrap_or("/");
    match request.method.as_str() {
        "GET" | "HEAD" => route_get(path, state),
        "POST" => route_post(path, request, state),
        _ => error_response(405, "method_not_allowed", "Use GET or POST."),
    }
}

fn route_get(path: &str, state: &Arc<Mutex<CoreState>>) -> Response {
    match path {
        "/healthz" => json_response(200, &json!({ "ok": true, "version": crate::VERSION })),
        "/api/state" => state_response(state),
        "/api/stats" => stats_response(state),
        "/api/preview" => preview_response(state),
        "/" | "/index.html" => Response::asset(200, "text/html; charset=utf-8", INDEX_HTML.as_bytes(), true),
        "/styles.css" => Response::asset(200, "text/css; charset=utf-8", STYLES_CSS.as_bytes(), false),
        "/app.js" => Response::asset(200, "text/javascript; charset=utf-8", APP_JS.as_bytes(), false),
        "/favicon.svg" => Response::asset(200, "image/svg+xml", FAVICON_SVG.as_bytes(), false),
        "/assets/inter-latin-wght-normal.woff2" => {
            Response::asset(200, "font/woff2", INTER_FONT, false)
        }
        _ => error_response(404, "not_found", "That page does not exist."),
    }
}

fn route_post(path: &str, request: &Request, state: &Arc<Mutex<CoreState>>) -> Response {
    match path {
        "/api/import" => import_route(request, state),
        "/api/rescan" => rescan_route(state),
        "/api/roots" => roots_route(request, state),
        "/api/launch" => launch_route(request, state),
        "/api/profile" => profile_route(request, state),
        "/api/override" => override_route(request, state),
        "/api/remove" => remove_route(request, state),
        _ => error_response(404, "not_found", "That API route does not exist."),
    }
}

fn lock_state(state: &Arc<Mutex<CoreState>>) -> std::sync::MutexGuard<'_, CoreState> {
    match state.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn root_owner(games: &[Game], roots: &[LibraryRoot]) -> Vec<Option<usize>> {
    games
        .iter()
        .map(|game| {
            let install = Path::new(&game.install_dir);
            let mut best: Option<(usize, usize)> = None;
            for (index, root) in roots.iter().enumerate() {
                if root.store != game.store || !install.starts_with(&root.path) {
                    continue;
                }
                let depth = root.path.as_os_str().len();
                if best.map_or(true, |(_, best_depth)| depth > best_depth) {
                    best = Some((index, depth));
                }
            }
            best.map(|(index, _)| index)
        })
        .collect()
}

fn visible_roots(games: &[Game], roots: &[LibraryRoot]) -> Vec<LibraryRoot> {
    let mut counts = vec![0usize; roots.len()];
    for owner in root_owner(games, roots).into_iter().flatten() {
        counts[owner] += 1;
    }
    roots
        .iter()
        .zip(counts)
        .filter(|(_, count)| *count > 0)
        .map(|(root, count)| LibraryRoot {
            game_count: count,
            ..root.clone()
        })
        .collect()
}

fn restrict_library_to_roots(library: &mut crate::model::Library, selected: &[(Store, String)]) {
    let owners = root_owner(&library.games, &library.roots);
    let keep: Vec<bool> = library
        .roots
        .iter()
        .map(|root| {
            let path = root.path.to_string_lossy();
            selected
                .iter()
                .any(|(store, chosen)| *store == root.store && *chosen == path)
        })
        .collect();
    let mut games = Vec::with_capacity(library.games.len());
    for (game, owner) in library.games.drain(..).zip(owners) {
        if owner.map_or(false, |index| keep[index]) {
            games.push(game);
        }
    }
    library.games = games;
    let roots = std::mem::take(&mut library.roots);
    library.roots = roots
        .into_iter()
        .enumerate()
        .filter(|(index, _)| keep[*index])
        .map(|(_, root)| root)
        .collect();
}

fn preview_response(state: &Arc<Mutex<CoreState>>) -> Response {
    let (config, scan_env) = {
        let core = lock_state(state);
        (core.app.config().clone(), core.scan_env.clone())
    };
    let library = scan::import_library(&config, &scan_env);
    let roots = visible_roots(&library.games, &library.roots);
    let body = json!({
        "ok": true,
        "total": library.games.len(),
        "roots": roots,
        "warnings": library.warnings,
    });
    json_response(200, &body)
}

const HISTORY_IN_STATE: usize = 20;

fn drain_exits(core: &mut CoreState) {
    let exits = core.launcher.take_exits();
    if !exits.is_empty() {
        let _ = core.app.record_exits(exits);
    }
}

fn state_response(state: &Arc<Mutex<CoreState>>) -> Response {
    let mut core = lock_state(state);
    let running = core.launcher.refresh();
    drain_exits(&mut core);
    let games = core.app.library().games.clone();
    let roots = visible_roots(&games, &core.app.library().roots);
    let history = core.app.history();
    let recent_history = &history[history.len().saturating_sub(HISTORY_IN_STATE)..];
    let body = json!({
        "version": crate::VERSION,
        "platform": std::env::consts::OS,
        "data_dir": core.app.data_dir().to_string_lossy().to_string(),
        "games": games,
        "roots": roots,
        "imported_at": core.app.library().imported_at,
        "warnings": core.app.library().warnings.clone(),
        "running": running,
        "custom_roots": core.app.config().custom_roots.clone(),
        "hidden_count": core.app.hidden_count(),
        "supported_stores": supported_stores(),
        "profiles": core.app.config().profiles.clone(),
        "history": recent_history,
    });
    json_response(200, &body)
}

fn supported_stores() -> Value {
    json!([
        { "id": "steam", "label": "Steam", "auto": true, "note": "Steam libraries and app manifests" },
        { "id": "epic", "label": "Epic Games", "auto": true, "note": "Epic manifests and Heroic" },
        { "id": "gog", "label": "GOG", "auto": true, "note": "Heroic installs and GOG game folders" },
        { "id": "itch", "label": "itch.io", "auto": true, "note": "itch app install folders" },
        { "id": "ea", "label": "EA App", "auto": true, "note": "EA Games and Origin Games folders" },
        { "id": "ubisoft", "label": "Ubisoft Connect", "auto": true, "note": "Ubisoft Game Launcher games folder" },
        { "id": "battlenet", "label": "Battle.net", "auto": true, "note": "Blizzard game folders in Program Files" },
        { "id": "xbox", "label": "Xbox", "auto": true, "note": "XboxGames install folders" },
        { "id": "lutris", "label": "Lutris", "auto": true, "note": "Lutris native Linux game entries" },
        { "id": "local", "label": "Game folder", "auto": false, "note": "Any folder you add" },
    ])
}

fn stats_response(state: &Arc<Mutex<CoreState>>) -> Response {
    let mut core = lock_state(state);
    let running = core.launcher.refresh();
    drain_exits(&mut core);
    let stats = runtime::snapshot(core.started_at);
    let body = json!({
        "rss_bytes": stats.rss_bytes,
        "cpu_seconds": stats.cpu_seconds,
        "uptime_seconds": stats.uptime_seconds,
        "games_loaded": core.app.library().games.len(),
        "running_count": running.len(),
        "platform": std::env::consts::OS,
    });
    json_response(200, &body)
}

struct ImportData {
    total: usize,
    hidden: usize,
    games: Vec<Game>,
    roots: Vec<LibraryRoot>,
    warnings: Vec<String>,
    imported_at: Option<u64>,
}

fn parse_selected_roots(body: &Map<String, Value>) -> Option<Vec<(Store, String)>> {
    let list = body.get("selected_roots")?.as_array()?;
    if list.is_empty() {
        return None;
    }
    let mut selected = Vec::with_capacity(list.len());
    for item in list {
        let store = item
            .get("store")
            .and_then(Value::as_str)
            .and_then(|value| serde_json::from_value::<Store>(Value::String(value.to_string())).ok());
        let path = item.get("path").and_then(Value::as_str).filter(|path| !path.is_empty());
        match (store, path) {
            (Some(store), Some(path)) => selected.push((store, path.to_string())),
            _ => return None,
        }
    }
    Some(selected)
}

fn run_import(
    core: &mut CoreState,
    restore_hidden: bool,
    selected_roots: Option<&[(Store, String)]>,
) -> Result<ImportData, (u16, &'static str, String)> {
    if restore_hidden {
        core.app
            .clear_hidden()
            .map_err(|message| (500, "save_failed", message))?;
    }
    let config: Config = core.app.config().clone();
    let mut library = scan::import_library(&config, &core.scan_env);
    if let Some(selected) = selected_roots {
        restrict_library_to_roots(&mut library, selected);
    }
    core.app
        .set_library_from_scan(library)
        .map_err(|message| (500, "save_failed", message))?;
    let library = core.app.library();
    let games = library.games.clone();
    Ok(ImportData {
        total: games.len(),
        hidden: core.app.hidden_count(),
        roots: visible_roots(&games, &library.roots),
        games,
        warnings: library.warnings.clone(),
        imported_at: library.imported_at,
    })
}

fn import_payload(data: ImportData, message: String) -> Value {
    json!({
        "ok": true,
        "added": data.total,
        "total": data.total,
        "hidden": data.hidden,
        "games": data.games,
        "roots": data.roots,
        "warnings": data.warnings,
        "imported_at": data.imported_at,
        "message": message,
    })
}

fn import_message(games: usize, libraries: usize) -> String {
    if games == 0 {
        return "No installed games found yet. Add a game folder below to index it.".to_string();
    }
    let game_word = if games == 1 { "game" } else { "games" };
    if libraries == 0 {
        return format!("Imported {games} {game_word}.");
    }
    let library_word = if libraries == 1 { "library" } else { "libraries" };
    format!("Imported {games} {game_word} across {libraries} {library_word}.")
}

fn roots_message(games: usize) -> String {
    if games == 0 {
        return "That folder is saved, but no launchable games were found in it yet.".to_string();
    }
    let game_word = if games == 1 { "game" } else { "games" };
    format!("Added {games} {game_word} from that folder.")
}

fn import_route(request: &Request, state: &Arc<Mutex<CoreState>>) -> Response {
    let body = match parse_json_object(request, true) {
        Ok(body) => body,
        Err(failure) => return error_response(failure.0, failure.1, failure.2),
    };
    let restore_hidden = body
        .get("restore_hidden")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let selected_roots = parse_selected_roots(&body);

    let mut core = lock_state(state);
    match run_import(&mut core, restore_hidden, selected_roots.as_deref()) {
        Ok(data) => {
            let message = import_message(data.total, data.roots.len());
            json_response(200, &import_payload(data, message))
        }
        Err((status, code, message)) => error_response(status, code, message),
    }
}

fn game_changed(old: &Game, new: &Game) -> bool {
    old.title != new.title
        || old.executable != new.executable
        || old.install_dir != new.install_dir
        || old.launch_kind != new.launch_kind
        || old.size_bytes != new.size_bytes
        || old.app_id != new.app_id
        || old.args != new.args
        || old.needs_executable != new.needs_executable
}

fn rescan_route(state: &Arc<Mutex<CoreState>>) -> Response {
    let mut core = lock_state(state);
    let before: BTreeMap<String, Game> = core
        .app
        .library()
        .games
        .iter()
        .map(|game| (game.id.clone(), game.clone()))
        .collect();
    let config: Config = core.app.config().clone();
    let library = scan::import_library(&config, &core.scan_env);
    let after: HashSet<&str> = library.games.iter().map(|game| game.id.as_str()).collect();
    let added = library
        .games
        .iter()
        .filter(|game| !before.contains_key(&game.id))
        .count();
    let removed = before.keys().filter(|id| !after.contains(id.as_str())).count();
    let updated = library
        .games
        .iter()
        .filter(|game| before.get(&game.id).is_some_and(|old| game_changed(old, game)))
        .count();
    let total = library.games.len();
    let unchanged = total.saturating_sub(added + updated);
    let warnings = library.warnings.clone();
    let imported_at = library.imported_at;
    let changed = added + removed + updated > 0;
    let games = if changed {
        if let Err(message) = core.app.set_library_from_scan(library) {
            return error_response(500, "save_failed", message);
        }
        core.app.library().games.clone()
    } else {
        core.app.library().games.clone()
    };
    let roots = visible_roots(&games, &core.app.library().roots);
    let message = if changed {
        format!(
            "Rescan updated the index: {added} added, {removed} removed, {updated} updated."
        )
    } else {
        format!(
            "Up to date: {} unchanged.",
            if total == 1 { "1 game".to_string() } else { format!("{total} games") }
        )
    };
    let data = ImportData {
        total,
        hidden: core.app.hidden_count(),
        roots,
        games,
        warnings,
        imported_at,
    };
    json_response(
        200,
        &json!({
            "ok": true,
            "added": added,
            "removed": removed,
            "updated": updated,
            "unchanged": unchanged,
            "total": data.total,
            "hidden": data.hidden,
            "games": data.games,
            "roots": data.roots,
            "warnings": data.warnings,
            "imported_at": data.imported_at,
            "message": message,
        }),
    )
}

fn roots_route(request: &Request, state: &Arc<Mutex<CoreState>>) -> Response {
    let body = match parse_json_object(request, false) {
        Ok(body) => body,
        Err(failure) => return error_response(failure.0, failure.1, failure.2),
    };
    let raw_path = body.get("path").and_then(Value::as_str).unwrap_or("");
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return error_response(400, "invalid_path", "Enter a folder path first.");
    }

    let mut core = lock_state(state);
    let before = core.app.library().games.len();
    if let Err(message) = core.app.add_custom_root(Path::new(trimmed)) {
        return error_response(400, "invalid_path", message);
    }
    match run_import(&mut core, false, None) {
        Ok(data) => {
            let message = roots_message(data.total.saturating_sub(before));
            json_response(200, &import_payload(data, message))
        }
        Err((status, code, message)) => error_response(status, code, message),
    }
}

fn launch_route(request: &Request, state: &Arc<Mutex<CoreState>>) -> Response {
    let body = match parse_json_object(request, false) {
        Ok(body) => body,
        Err(failure) => return error_response(failure.0, failure.1, failure.2),
    };
    let id = match body.get("id").and_then(Value::as_str).filter(|id| !id.trim().is_empty()) {
        Some(id) => id,
        None => {
            return error_response(400, "invalid_request", "Choose a game to launch first.");
        }
    };

    let mut core = lock_state(state);
    core.launcher.refresh();
    let game = match core.app.game(id) {
        Some(game) => game.clone(),
        None => {
            return error_response(
                404,
                "not_found",
                "That game is not in the index. Re-import your libraries.",
            );
        }
    };

    let profile = core.app.profile(&game.id);
    let outcome = core.launcher.launch(&game, &profile);
    drain_exits(&mut core);
    match outcome {
        Ok(run) => {
            let running = run.running;
            let message = if running {
                format!("{} is launching straight from disk.", game.title)
            } else {
                format!("{} started and exited right away.", game.title)
            };
            json_response(
                200,
                &json!({
                    "ok": true,
                    "running": running,
                    "process": run,
                    "message": message,
                }),
            )
        }
        Err(err) => {
            let status = if err.code == "already_running" { 409 } else { 422 };
            error_response(status, err.code, err.message)
        }
    }
}

fn valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    key.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn profile_route(request: &Request, state: &Arc<Mutex<CoreState>>) -> Response {
    let body = match parse_json_object(request, true) {
        Ok(body) => body,
        Err(failure) => return error_response(failure.0, failure.1, failure.2),
    };
    let id = match body.get("id").and_then(Value::as_str).filter(|id| !id.trim().is_empty()) {
        Some(id) => id,
        None => return error_response(400, "invalid_request", "Choose a game to update first."),
    };

    let mut profile = LaunchProfile::default();

    if let Some(value) = body.get("args") {
        let Some(list) = value.as_array() else {
            return error_response(400, "invalid_profile", "Launch arguments must be a list of text values.");
        };
        if list.len() > 32 {
            return error_response(400, "invalid_profile", "Keep custom launch arguments to 32 or fewer.");
        }
        for item in list {
            let Some(text) = item.as_str() else {
                return error_response(400, "invalid_profile", "Launch arguments must be text values.");
            };
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.len() > 300 {
                return error_response(400, "invalid_profile", "One launch argument is longer than 300 characters.");
            }
            profile.args.push(trimmed.to_string());
        }
    }

    if let Some(value) = body.get("env") {
        let Some(map) = value.as_object() else {
            return error_response(400, "invalid_profile", "Environment variables must be a set of names and values.");
        };
        if map.len() > 30 {
            return error_response(400, "invalid_profile", "Keep environment variables to 30 or fewer.");
        }
        for (key, value) in map {
            if !valid_env_key(key) {
                return error_response(
                    400,
                    "invalid_profile",
                    format!("{key} is not a valid environment variable name. Use letters, digits and underscores, starting with a letter or underscore."),
                );
            }
            let Some(value) = value.as_str() else {
                return error_response(400, "invalid_profile", format!("The value for {key} must be text."));
            };
            if value.len() > 500 || value.contains('\0') {
                return error_response(400, "invalid_profile", format!("The value for {key} is too long or contains an invalid character."));
            }
            if !value.is_empty() {
                profile.env.insert(key.clone(), value.to_string());
            }
        }
    }

    if let Some(value) = body.get("working_dir") {
        let trimmed = value.as_str().unwrap_or("").trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if !path.is_dir() {
                return error_response(422, "invalid_profile", format!("That working folder was not found: {}", path.display()));
            }
            profile.working_dir = Some(path);
        }
    }

    if let Some(value) = body.get("proton") {
        let trimmed = value.as_str().unwrap_or("").trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if !path.is_file() {
                return error_response(422, "invalid_profile", format!("That Proton runtime was not found: {}", path.display()));
            }
            profile.proton = Some(path);
        }
    }

    let mut core = lock_state(state);
    let title = match core.app.game(id) {
        Some(game) => game.title.clone(),
        None => {
            return error_response(404, "not_found", "That game is not in the index. Re-import your libraries.");
        }
    };
    match core.app.set_profile(id, profile) {
        Ok(saved) => {
            let message = if saved.is_empty() {
                format!("Launch options cleared for {}.", title)
            } else {
                format!("Launch options saved for {}.", title)
            };
            json_response(200, &json!({ "ok": true, "id": id, "profile": saved, "message": message }))
        }
        Err(message) => error_response(500, "save_failed", message),
    }
}

fn override_route(request: &Request, state: &Arc<Mutex<CoreState>>) -> Response {
    let body = match parse_json_object(request, false) {
        Ok(body) => body,
        Err(failure) => return error_response(failure.0, failure.1, failure.2),
    };
    let id = match body.get("id").and_then(Value::as_str).filter(|id| !id.trim().is_empty()) {
        Some(id) => id,
        None => {
            return error_response(400, "invalid_request", "Choose a game to update first.");
        }
    };
    let executable = match body.get("executable").and_then(Value::as_str) {
        Some(executable) => executable,
        None => {
            return error_response(
                400,
                "invalid_request",
                "Choose an executable inside the game's folder.",
            );
        }
    };

    let mut core = lock_state(state);
    match core.app.set_override(id, Path::new(executable)) {
        Ok(game) => json_response(
            200,
            &json!({
                "ok": true,
                "game": game,
                "message": format!("Executable updated for {}.", game.title),
            }),
        ),
        Err(message) => error_response(400, "invalid_override", message),
    }
}

fn remove_route(request: &Request, state: &Arc<Mutex<CoreState>>) -> Response {
    let body = match parse_json_object(request, false) {
        Ok(body) => body,
        Err(failure) => return error_response(failure.0, failure.1, failure.2),
    };
    let id = match body.get("id").and_then(Value::as_str).filter(|id| !id.trim().is_empty()) {
        Some(id) => id,
        None => return error_response(400, "invalid_request", "Choose a game to remove first."),
    };

    let mut core = lock_state(state);
    match core.app.hide_game(id) {
        Ok(game) => json_response(
            200,
            &json!({
                "ok": true,
                "id": id,
                "message": format!(
                    "Removed {} from the index. Files on disk were not touched.",
                    game.title
                ),
            }),
        ),
        Err(message) => error_response(404, "not_found", message),
    }
}

fn parse_json_object(
    request: &Request,
    allow_empty: bool,
) -> Result<Map<String, Value>, (u16, &'static str, String)> {
    let text = std::str::from_utf8(&request.body).map_err(|_| {
        (
            400,
            "invalid_request",
            "The request body is not valid JSON.".to_string(),
        )
    })?;
    if text.trim().is_empty() {
        if allow_empty {
            return Ok(Map::new());
        }
        return Err((
            400,
            "invalid_request",
            "Send a JSON object in the request body.".to_string(),
        ));
    }
    let value: Value = serde_json::from_str(text).map_err(|_| {
        (
            400,
            "invalid_request",
            "The request body is not valid JSON.".to_string(),
        )
    })?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err((
            400,
            "invalid_request",
            "The request body must be a JSON object.".to_string(),
        )),
    }
}

fn host_allowed(host: &str) -> bool {
    let hostname = strip_port(host.trim())
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if hostname == "127.0.0.1" || hostname == "localhost" {
        return true;
    }
    hostname.len() > ".vercel.run".len() && hostname.ends_with(".vercel.run")
}

fn strip_port(authority: &str) -> &str {
    if let Some(rest) = authority.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            return &authority[..end + 2];
        }
    }
    match authority.rsplit_once(':') {
        Some((host, port))
            if !host.contains(':')
                && !port.is_empty()
                && port.chars().all(|ch| ch.is_ascii_digit()) =>
        {
            host
        }
        _ => authority,
    }
}

fn origin_allowed(origin: &str) -> bool {
    let origin = origin.trim();
    let (scheme, rest) = match origin.split_once("://") {
        Some(parts) => parts,
        None => return false,
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = match authority.rsplit_once('@') {
        Some((_, host)) => host,
        None => authority,
    };
    host_allowed(host_port)
}

type HttpFailure = (u16, &'static str, String);

struct Request {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn read(stream: &mut TcpStream) -> Result<Option<Request>, HttpFailure> {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            if let Some(position) = find_bytes(&buffer, b"\r\n\r\n") {
                break position + 4;
            }
            if buffer.len() > MAX_HEADER_BYTES {
                return Err((
                    400,
                    "bad_request",
                    "The request headers are too large.".to_string(),
                ));
            }
            let read = stream.read(&mut chunk).map_err(|_| {
                (
                    400,
                    "bad_request",
                    "Could not read the request.".to_string(),
                )
            })?;
            if read == 0 {
                if buffer.is_empty() {
                    return Ok(None);
                }
                return Err((
                    400,
                    "bad_request",
                    "The request ended before its headers were complete.".to_string(),
                ));
            }
            buffer.extend_from_slice(&chunk[..read]);
        };

        if header_end > MAX_HEADER_BYTES {
            return Err((
                400,
                "bad_request",
                "The request headers are too large.".to_string(),
            ));
        }

        let head = std::str::from_utf8(&buffer[..header_end - 4]).map_err(|_| {
            (
                400,
                "bad_request",
                "The request headers are not valid text.".to_string(),
            )
        })?;
        let mut lines = head.split("\r\n");
        let request_line = lines.next().ok_or_else(|| {
            (
                400,
                "bad_request",
                "The request line is missing.".to_string(),
            )
        })?;
        let parts: Vec<&str> = request_line.split_whitespace().collect();
        if parts.len() != 3 {
            return Err((
                400,
                "bad_request",
                "The request line is malformed.".to_string(),
            ));
        }
        let method = parts[0];
        let target = parts[1];
        let version = parts[2];
        if method.is_empty()
            || !method.chars().all(|ch| ch.is_ascii_uppercase())
            || !version.starts_with("HTTP/1.")
        {
            return Err((
                400,
                "bad_request",
                "The request line is malformed.".to_string(),
            ));
        }
        if !target.starts_with('/') && target != "*" {
            return Err((
                400,
                "bad_request",
                "The request target is malformed.".to_string(),
            ));
        }

        let mut headers: Vec<(String, String)> = Vec::new();
        for line in lines {
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(':').ok_or_else(|| {
                (
                    400,
                    "bad_request",
                    "A request header is malformed.".to_string(),
                )
            })?;
            let name = name.trim();
            if name.is_empty() || name.chars().any(|ch| ch.is_whitespace()) {
                return Err((
                    400,
                    "bad_request",
                    "A request header is malformed.".to_string(),
                ));
            }
            headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
        }

        if headers
            .iter()
            .any(|(name, _)| name == "transfer-encoding")
        {
            return Err((
                400,
                "bad_request",
                "Chunked request bodies are not supported.".to_string(),
            ));
        }

        let mut content_length: Option<usize> = None;
        for (name, value) in &headers {
            if name == "content-length" {
                let parsed = value.parse::<usize>().map_err(|_| {
                    (
                        400,
                        "bad_request",
                        "The Content-Length header is not a number.".to_string(),
                    )
                })?;
                content_length = Some(parsed);
            }
        }
        let content_length = content_length.unwrap_or(0);
        if content_length > MAX_BODY_BYTES {
            return Err((
                413,
                "payload_too_large",
                "The request body is too large.".to_string(),
            ));
        }

        let already = &buffer[header_end..];
        let taken = already.len().min(content_length);
        let mut body = already[..taken].to_vec();
        while body.len() < content_length {
            let want = content_length - body.len();
            let start = body.len();
            body.resize(start + want.min(4096), 0);
            let read = stream
                .read(&mut body[start..])
                .map_err(|_| {
                    (
                        400,
                        "bad_request",
                        "Could not read the request body.".to_string(),
                    )
                })?;
            if read == 0 {
                body.truncate(start);
                return Err((
                    400,
                    "bad_request",
                    "The request body ended early.".to_string(),
                ));
            }
            body.truncate(start + read);
        }

        Ok(Some(Request {
            method: method.to_string(),
            target: target.to_string(),
            headers,
            body,
        }))
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header_name, _)| header_name == name)
            .map(|(_, value)| value.as_str())
    }
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

struct Response {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
    html: bool,
}

impl Response {
    fn asset(status: u16, content_type: &'static str, body: &[u8], html: bool) -> Self {
        Self {
            status,
            content_type,
            body: body.to_vec(),
            html,
        }
    }

    fn json(status: u16, body: Vec<u8>) -> Self {
        Self {
            status,
            content_type: "application/json; charset=utf-8",
            body,
            html: false,
        }
    }
}

fn json_response<T: Serialize>(status: u16, value: &T) -> Response {
    match serde_json::to_vec(value) {
        Ok(body) => Response::json(status, body),
        Err(_) => error_response(
            500,
            "internal_error",
            "Could not encode the response.",
        ),
    }
}

fn error_response(status: u16, code: &'static str, message: impl Into<String>) -> Response {
    let payload = json!({
        "ok": false,
        "error": {
            "code": code,
            "message": message.into(),
        }
    });
    match serde_json::to_vec(&payload) {
        Ok(body) => Response::json(status, body),
        Err(_) => Response::json(
            status,
            b"{\"ok\":false,\"error\":{\"code\":\"internal_error\",\"message\":\"Could not encode the error.\"}}"
                .to_vec(),
        ),
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        422 => "Unprocessable Entity",
        500 => "Internal Server Error",
        _ => "OK",
    }
}

fn write_response(stream: &mut TcpStream, response: &Response, head_only: bool) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\n",
        response.status,
        reason_phrase(response.status),
        response.content_type,
        response.body.len()
    );
    if response.html {
        head.push_str("Content-Security-Policy: ");
        head.push_str(CONTENT_SECURITY_POLICY);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    if !head_only {
        stream.write_all(&response.body)?;
    }
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::io::{Read, Write};
    use std::net::{IpAddr, Ipv4Addr, TcpStream};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct TestServer {
        addr: SocketAddr,
        dir: PathBuf,
        _handle: ServerHandle,
    }

    impl TestServer {
        fn start() -> Self {
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!(
                "ruster-server-test-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            let home = dir.join("home");
            std::fs::create_dir_all(&home).unwrap();
            let env = ScanEnv::for_home(&home);
            Self::start_with_env(dir, env)
        }

        fn start_with_env(dir: PathBuf, env: ScanEnv) -> Self {
            let data_dir = dir.join("data");
            let state = Arc::new(Mutex::new(CoreState::load(data_dir, env)));
            let handle = start(0, state).unwrap();
            let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), handle.port());
            Self {
                addr,
                dir,
                _handle: handle,
            }
        }

        fn port(&self) -> u16 {
            self.addr.port()
        }

        fn raw(&self, bytes: &[u8]) -> Reply {
            let mut stream = TcpStream::connect(self.addr).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream.write_all(bytes).unwrap();
            stream.flush().unwrap();
            let mut raw = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => raw.extend_from_slice(&chunk[..n]),
                    Err(_) => break,
                }
            }
            Reply::parse(&raw)
        }

        fn get(&self, path: &str) -> Reply {
            self.raw(
                format!(
                    "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
                    self.port()
                )
                .as_bytes(),
            )
        }

        fn post(&self, path: &str, content_type: Option<&str>, body: &str) -> Reply {
            self.post_with_origin(path, content_type, body, None)
        }

        fn post_json(&self, path: &str, body: &str) -> Reply {
            self.post(path, Some("application/json"), body)
        }

        fn post_with_origin(
            &self,
            path: &str,
            content_type: Option<&str>,
            body: &str,
            origin: Option<&str>,
        ) -> Reply {
            let mut request = format!(
                "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n",
                self.port()
            );
            if let Some(ct) = content_type {
                request.push_str(&format!("Content-Type: {ct}\r\n"));
            }
            if let Some(origin) = origin {
                request.push_str(&format!("Origin: {origin}\r\n"));
            }
            request.push_str(&format!(
                "Content-Length: {}\r\n\r\n{body}",
                body.len()
            ));
            self.raw(request.as_bytes())
        }
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    struct Reply {
        status: u16,
        headers: String,
        body: String,
    }

    impl Reply {
        fn parse(raw: &[u8]) -> Self {
            let text = String::from_utf8_lossy(raw).to_string();
            let (head, body) = match text.find("\r\n\r\n") {
                Some(pos) => (&text[..pos], text[pos + 4..].to_string()),
                None => (text.as_str(), String::new()),
            };
            let status = head
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|code| code.parse::<u16>().ok())
                .unwrap_or(0);
            Self {
                status,
                headers: head.to_ascii_lowercase(),
                body,
            }
        }

        fn json(&self) -> Value {
            serde_json::from_str(&self.body).expect("response body should be JSON")
        }
    }

    #[test]
    fn health_and_state_return_expected_shape() {
        let server = TestServer::start();
        let health = server.get("/healthz");
        assert_eq!(health.status, 200);
        let health_json = health.json();
        assert_eq!(health_json["ok"], true);
        assert_eq!(health_json["version"], crate::VERSION);

        let state = server.get("/api/state");
        assert_eq!(state.status, 200);
        let json = state.json();
        assert_eq!(json["version"], crate::VERSION);
        assert_eq!(json["platform"], std::env::consts::OS);
        assert!(json["games"].as_array().unwrap().is_empty());
        assert!(json["roots"].as_array().unwrap().is_empty());
        assert_eq!(json["hidden_count"], 0);
        assert_eq!(json["supported_stores"].as_array().unwrap().len(), 10);
        assert!(json["data_dir"].as_str().unwrap().contains("ruster-server-test"));

        let state_query = server.get("/api/state?refresh=1");
        assert_eq!(state_query.status, 200);
        assert_eq!(state_query.json()["version"], crate::VERSION);
    }

    #[test]
    fn index_serves_html_with_csp_and_head_omits_body() {
        let server = TestServer::start();
        let index = server.get("/");
        assert_eq!(index.status, 200);
        assert!(index.body.contains("Ruster"));
        assert!(index.headers.contains("text/html"));
        assert!(index.headers.contains("content-security-policy: default-src 'self'"));
        assert!(index.headers.contains("script-src 'self'"));
        assert!(index.headers.contains("x-content-type-options: nosniff"));
        assert!(index.headers.contains("referrer-policy: no-referrer"));
        assert!(index.headers.contains("cache-control: no-store"));
        assert!(index.headers.contains("connection: close"));

        let explicit = server.get("/index.html");
        assert_eq!(explicit.status, 200);
        assert_eq!(explicit.body, index.body);

        let css = server.get("/styles.css");
        assert_eq!(css.status, 200);
        assert!(css.headers.contains("text/css"));

        let js = server.get("/app.js");
        assert_eq!(js.status, 200);
        assert!(js.headers.contains("javascript"));

        let favicon = server.get("/favicon.svg");
        assert_eq!(favicon.status, 200);
        assert!(favicon.headers.contains("image/svg+xml"));

        let font = server.get("/assets/inter-latin-wght-normal.woff2");
        assert_eq!(font.status, 200);
        assert!(font.headers.contains("font/woff2"));
        assert!(!font.body.is_empty());

        let head = server.raw(
            format!(
                "HEAD / HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
                server.port()
            )
            .as_bytes(),
        );
        assert_eq!(head.status, 200);
        assert!(head.body.is_empty());
        assert!(head.headers.contains("content-length:"));
        assert!(head.headers.contains("content-security-policy:"));
    }

    #[test]
    fn unknown_paths_return_json_404() {
        let server = TestServer::start();
        let missing = server.get("/does-not-exist");
        assert_eq!(missing.status, 404);
        let json = missing.json();
        assert_eq!(json["ok"], false);
        assert_eq!(json["error"]["code"], "not_found");
        assert!(json["error"]["message"].as_str().unwrap().len() > 3);

        let unknown_api = server.post_json("/api/unknown", "{}");
        assert_eq!(unknown_api.status, 404);
        assert_eq!(unknown_api.json()["error"]["code"], "not_found");

        let form = server.post("/api/import", Some("text/plain"), "{}");
        assert_eq!(form.status, 415);
        assert_eq!(form.json()["ok"], false);
    }

    #[test]
    fn host_header_must_be_loopback_or_preview_host() {
        let server = TestServer::start();
        let evil = server.raw(
            b"GET /healthz HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(evil.status, 403);
        assert_eq!(evil.json()["ok"], false);

        let lookalike = server.raw(
            b"GET /healthz HTTP/1.1\r\nHost: evil.vercel.run.example.com\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(lookalike.status, 403);

        let localhost = server.raw(
            b"GET /healthz HTTP/1.1\r\nHost: localhost:3000\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(localhost.status, 200);

        let preview = server.raw(
            b"GET /healthz HTTP/1.1\r\nHost: ruster-preview-abc.vercel.run\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(preview.status, 200);

        let missing = server.raw(b"GET /healthz HTTP/1.1\r\nConnection: close\r\n\r\n");
        assert_eq!(missing.status, 403);
    }

    #[test]
    fn post_requires_json_content_type_and_valid_origin() {
        let server = TestServer::start();
        let plain = server.post("/api/import", Some("text/plain"), "{}");
        assert_eq!(plain.status, 415);
        assert_eq!(plain.json()["error"]["code"], "unsupported_media_type");

        let none = server.post("/api/import", None, "");
        assert_eq!(none.status, 415);

        let ok = server.post_json("/api/import", "{}");
        assert_eq!(ok.status, 200);

        let evil_origin = server.post_with_origin(
            "/api/import",
            Some("application/json"),
            "{}",
            Some("https://evil.example"),
        );
        assert_eq!(evil_origin.status, 403);

        let null_origin = server.post_with_origin(
            "/api/import",
            Some("application/json"),
            "{}",
            Some("null"),
        );
        assert_eq!(null_origin.status, 403);

        let loopback_origin = server.post_with_origin(
            "/api/import",
            Some("application/json"),
            "{}",
            Some(&format!("http://127.0.0.1:{}", server.port())),
        );
        assert_eq!(loopback_origin.status, 200);

        let preview_origin = server.post_with_origin(
            "/api/import",
            Some("application/json"),
            "{}",
            Some("https://ruster.vercel.run"),
        );
        assert_eq!(preview_origin.status, 200);
    }

    #[test]
    fn import_returns_added_zero_on_empty_environment() {
        let server = TestServer::start();
        let imported = server.post_json("/api/import", "");
        assert_eq!(imported.status, 200);
        let json = imported.json();
        assert_eq!(json["ok"], true);
        assert_eq!(json["added"], 0);
        assert_eq!(json["total"], 0);
        assert_eq!(json["hidden"], 0);
        assert!(json["games"].as_array().unwrap().is_empty());
        assert!(json["roots"].as_array().unwrap().is_empty());
        assert_eq!(
            json["message"],
            "No installed games found yet. Add a game folder below to index it."
        );
        assert!(json["imported_at"].as_u64().is_some());

        let restored = server.post_json("/api/import", r#"{"restore_hidden":true}"#);
        assert_eq!(restored.status, 200);
        assert_eq!(restored.json()["ok"], true);

        let invalid = server.post_json("/api/import", "not json");
        assert_eq!(invalid.status, 400);
        assert_eq!(invalid.json()["error"]["code"], "invalid_request");

        let array = server.post_json("/api/import", "[]");
        assert_eq!(array.status, 400);
    }

    #[test]
    fn roots_validates_path_and_accepts_empty_folder() {
        let server = TestServer::start();
        let empty = server.post_json("/api/roots", r#"{"path":""}"#);
        assert_eq!(empty.status, 400);
        assert_eq!(empty.json()["error"]["code"], "invalid_path");
        assert_eq!(
            empty.json()["error"]["message"],
            "Enter a folder path first."
        );

        let blank = server.post_json("/api/roots", r#"{"path":"   "}"#);
        assert_eq!(blank.status, 400);
        assert_eq!(blank.json()["error"]["code"], "invalid_path");

        let missing = server.post_json("/api/roots", "{}");
        assert_eq!(missing.status, 400);
        assert_eq!(missing.json()["error"]["code"], "invalid_path");

        let nonexistent = server.post_json(
            "/api/roots",
            &format!(
                r#"{{"path":"{}/definitely-not-here"}}"#,
                server.dir.display()
            ),
        );
        assert_eq!(nonexistent.status, 400);
        assert_eq!(nonexistent.json()["error"]["code"], "invalid_path");

        let folder = server.dir.join("added-folder");
        std::fs::create_dir_all(&folder).unwrap();
        let added = server.post_json(
            "/api/roots",
            &json!({ "path": folder.to_string_lossy() }).to_string(),
        );
        assert_eq!(added.status, 200);
        let json = added.json();
        assert_eq!(json["ok"], true);
        assert_eq!(json["added"], 0);
        assert_eq!(
            json["message"],
            "That folder is saved, but no launchable games were found in it yet."
        );
        let state = server.get("/api/state");
        assert_eq!(state.json()["custom_roots"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn launch_validates_request_and_unknown_id() {
        let server = TestServer::start();
        let missing = server.post_json("/api/launch", "{}");
        assert_eq!(missing.status, 400);
        assert_eq!(missing.json()["error"]["code"], "invalid_request");

        let no_body = server.post("/api/launch", Some("application/json"), "");
        assert_eq!(no_body.status, 400);

        let unknown = server.post_json("/api/launch", r#"{"id":"steam-missing"}"#);
        assert_eq!(unknown.status, 404);
        let json = unknown.json();
        assert_eq!(json["ok"], false);
        assert_eq!(json["error"]["code"], "not_found");
        assert_eq!(
            json["error"]["message"],
            "That game is not in the index. Re-import your libraries."
        );
    }

    #[test]
    fn roots_only_count_visible_games() {
        use crate::model::{LaunchKind, Store};

        let game = |install: &str| Game {
            id: install.to_string(),
            title: install.to_string(),
            store: Store::Steam,
            app_id: None,
            install_dir: PathBuf::from(install),
            executable: PathBuf::from(install).join("game.sh"),
            args: Vec::new(),
            launch_kind: LaunchKind::Direct,
            size_bytes: 0,
            source: "Steam library".to_string(),
            needs_executable: false,
        };
        let root = |store: Store, path: &str, game_count: usize| LibraryRoot {
            store,
            path: PathBuf::from(path),
            game_count,
            source: "Test root".to_string(),
        };
        let roots = vec![
            root(Store::Steam, "/games/steam", 3),
            root(Store::Steam, "/games/steam/extra", 1),
            root(Store::Epic, "/games/epic", 1),
        ];
        let games = vec![
            game("/games/steam/alpha"),
            game("/games/steam/beta"),
            game("/games/steam/extra/gamma"),
        ];
        let visible = visible_roots(&games, &roots);
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].path, PathBuf::from("/games/steam"));
        assert_eq!(visible[0].game_count, 2);
        assert_eq!(visible[1].path, PathBuf::from("/games/steam/extra"));
        assert_eq!(visible[1].game_count, 1);
    }

    #[test]
    fn remove_and_override_validate_inputs() {
        let server = TestServer::start();

        let remove_missing = server.post_json("/api/remove", "{}");
        assert_eq!(remove_missing.status, 400);
        assert_eq!(remove_missing.json()["error"]["code"], "invalid_request");

        let remove_unknown = server.post_json("/api/remove", r#"{"id":"nope"}"#);
        assert_eq!(remove_unknown.status, 404);
        assert_eq!(remove_unknown.json()["error"]["code"], "not_found");

        let override_missing = server.post_json("/api/override", r#"{"id":"nope"}"#);
        assert_eq!(override_missing.status, 400);
        assert_eq!(override_missing.json()["error"]["code"], "invalid_request");

        let override_no_id = server.post_json("/api/override", r#"{"executable":"/bin/true"}"#);
        assert_eq!(override_no_id.status, 400);
        assert_eq!(override_no_id.json()["error"]["code"], "invalid_request");

        let override_unknown = server.post_json(
            "/api/override",
            r#"{"id":"nope","executable":"/bin/true"}"#,
        );
        assert_eq!(override_unknown.status, 400);
        assert_eq!(override_unknown.json()["error"]["code"], "invalid_override");

        let override_missing_file = server.post_json(
            "/api/override",
            &json!({
                "id": "nope",
                "executable": server.dir.join("missing.sh").to_string_lossy(),
            })
            .to_string(),
        );
        assert_eq!(override_missing_file.status, 400);
        assert_eq!(
            override_missing_file.json()["error"]["code"],
            "invalid_override"
        );
    }

    #[test]
    fn stats_returns_runtime_fields() {
        let server = TestServer::start();
        let reply = server.get("/api/stats");
        assert_eq!(reply.status, 200);
        let json = reply.json();
        assert_eq!(json["games_loaded"], 0);
        assert_eq!(json["running_count"], 0);
        assert_eq!(json["platform"], std::env::consts::OS);
        assert!(json["uptime_seconds"].is_u64());
        assert!(json.as_object().unwrap().contains_key("rss_bytes"));
        assert!(json.as_object().unwrap().contains_key("cpu_seconds"));
    }

    #[test]
    fn unsupported_methods_and_malformed_requests_are_rejected() {
        let server = TestServer::start();
        let options = server.raw(
            format!(
                "OPTIONS /api/state HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
                server.port()
            )
            .as_bytes(),
        );
        assert_eq!(options.status, 405);
        assert_eq!(options.json()["ok"], false);

        let put = server.raw(
            format!(
                "PUT /api/state HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
                server.port()
            )
            .as_bytes(),
        );
        assert_eq!(put.status, 405);

        let garbage = server.raw(b"not-http\r\n\r\n");
        assert_eq!(garbage.status, 400);

        let bad_version = server.raw(
            b"GET /healthz HTTP/9\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(bad_version.status, 400);

        let too_big = server.raw(
            format!(
                "POST /api/import HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: 70000\r\nConnection: close\r\n\r\n",
                server.port()
            )
            .as_bytes(),
        );
        assert_eq!(too_big.status, 413);
    }

    #[test]
    fn preview_lists_roots_and_import_can_take_only_selected_roots() {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "ruster-server-preview-test-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let home = dir.join("home");
        let itch_root = home.join("itch/apps");
        let game_dir = home.join("Games/Drift");
        let lutris_dir = home.join(".config/lutris/games");
        for path in [
            itch_root.join("Glasshouse/Glasshouse.sh"),
            game_dir.join("Drift.sh"),
        ] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        std::fs::create_dir_all(&lutris_dir).unwrap();
        std::fs::write(
            lutris_dir.join("drift.yml"),
            format!(
                "game:\n  exe: {}\n  working_dir: {}\nname: Drift\n",
                game_dir.join("Drift.sh").display(),
                game_dir.display()
            ),
        )
        .unwrap();
        let env = ScanEnv {
            home: Some(home.clone()),
            xdg_config_home: Some(home.join(".config")),
            xdg_data_home: Some(home.join(".local/share")),
            itch_roots: vec![itch_root.clone()],
            lutris_config_dirs: vec![lutris_dir],
            ..ScanEnv::default()
        };
        let server = TestServer::start_with_env(dir.clone(), env);

        let preview = server.get("/api/preview");
        assert_eq!(preview.status, 200);
        let preview_json = preview.json();
        assert_eq!(preview_json["total"], 2);
        let roots = preview_json["roots"].as_array().unwrap();
        assert_eq!(roots.len(), 2);
        assert!(roots
            .iter()
            .any(|root| root["store"] == "itch" && root["game_count"] == 1));
        assert!(roots
            .iter()
            .any(|root| root["store"] == "lutris" && root["game_count"] == 1));

        let state = server.get("/api/state").json();
        assert!(
            state["games"].as_array().unwrap().is_empty(),
            "preview must not commit the import"
        );

        let body = json!({
            "selected_roots": [{ "store": "itch", "path": itch_root.to_string_lossy() }]
        })
        .to_string();
        let imported = server.post_json("/api/import", &body);
        assert_eq!(imported.status, 200);
        let imported_json = imported.json();
        assert_eq!(imported_json["total"], 1);
        assert_eq!(imported_json["games"][0]["store"], "itch");
        assert_eq!(imported_json["roots"].as_array().unwrap().len(), 1);

        let all = server.post_json("/api/import", "{}").json();
        assert_eq!(all["total"], 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profile_saves_validates_and_drives_launch_with_history() {
        let server = TestServer::start();
        let custom = server.dir.join("custom");
        let games_dir = custom.join("Signal Run");
        std::fs::create_dir_all(&games_dir).unwrap();
        let exe = games_dir.join("SignalRun.sh");
        let marker = server.dir.join("profile-marker.txt");
        std::fs::write(
            &exe,
            format!(
                "#!/bin/sh\n{{\nprintf 'args:%s\\n' \"$*\"\nprintf 'level:%s\\n' \"$RUSTER_TEST_LEVEL\"\nprintf 'pwd:%s\\n' \"$PWD\"\n}} > '{}'\nsleep 1\n",
                marker.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let added = server.post_json(
            "/api/roots",
            &json!({ "path": custom.to_string_lossy() }).to_string(),
        );
        assert_eq!(added.status, 200, "add root failed: {}", added.body);
        let state = server.get("/api/state").json();
        let games = state["games"].as_array().unwrap();
        assert_eq!(games.len(), 1, "state was: {state}");
        let game_id = games[0]["id"].as_str().unwrap().to_string();
        let title = games[0]["title"].as_str().unwrap().to_string();
        assert!(state["profiles"].as_object().unwrap().is_empty());
        assert!(state["history"].as_array().unwrap().is_empty());

        let bad_env = server.post_json(
            "/api/profile",
            &json!({ "id": game_id, "env": { "1BAD": "x" } }).to_string(),
        );
        assert_eq!(bad_env.status, 400);
        assert_eq!(bad_env.json()["error"]["code"], "invalid_profile");

        let bad_args = server.post_json(
            "/api/profile",
            &json!({ "id": game_id, "args": "--zone" }).to_string(),
        );
        assert_eq!(bad_args.status, 400);

        let missing_dir = server.post_json(
            "/api/profile",
            &json!({ "id": game_id, "working_dir": server.dir.join("missing-folder").to_string_lossy() }).to_string(),
        );
        assert_eq!(missing_dir.status, 422);
        assert_eq!(missing_dir.json()["error"]["code"], "invalid_profile");

        let missing_proton = server.post_json(
            "/api/profile",
            &json!({ "id": game_id, "proton": server.dir.join("no-proton").to_string_lossy() }).to_string(),
        );
        assert_eq!(missing_proton.status, 422);

        let unknown = server.post_json(
            "/api/profile",
            &json!({ "id": "missing-game", "args": ["a"] }).to_string(),
        );
        assert_eq!(unknown.status, 404);

        let alt = server.dir.join("alt-work");
        std::fs::create_dir_all(&alt).unwrap();
        let saved = server.post_json(
            "/api/profile",
            &json!({
                "id": game_id,
                "args": ["--zone", "harbor", "   ", "--mute"],
                "env": { "RUSTER_TEST_LEVEL": "7" },
                "working_dir": alt.to_string_lossy(),
            })
            .to_string(),
        );
        assert_eq!(saved.status, 200, "save failed: {}", saved.body);
        let saved_json = saved.json();
        assert_eq!(saved_json["profile"]["args"], json!(["--zone", "harbor", "--mute"]));
        assert_eq!(saved_json["profile"]["env"]["RUSTER_TEST_LEVEL"], "7");
        assert_eq!(saved_json["message"], format!("Launch options saved for {title}."));

        let state = server.get("/api/state").json();
        assert_eq!(state["profiles"][&game_id]["args"][1], "harbor");

        let launch = server.post_json("/api/launch", &json!({ "id": game_id }).to_string());
        assert_eq!(launch.status, 200, "launch failed: {}", launch.body);

        let mut marker_text = String::new();
        for _ in 0..100 {
            if let Ok(text) = std::fs::read_to_string(&marker) {
                if text.contains("pwd:") {
                    marker_text = text;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            marker_text.contains("args:--zone harbor --mute"),
            "marker was: {marker_text:?}"
        );
        assert!(marker_text.contains("level:7"), "marker was: {marker_text:?}");
        assert!(
            marker_text.contains(&format!("pwd:{}", alt.display())),
            "marker was: {marker_text:?}"
        );

        let mut recorded = None;
        for _ in 0..100 {
            let state = server.get("/api/state").json();
            if let Some(last) = state["history"].as_array().and_then(|list| list.last()) {
                if last["game_id"] == game_id.as_str() {
                    recorded = Some(last.clone());
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let last = recorded.expect("the game exit should be recorded in history");
        assert_eq!(last["title"], title.as_str());
        assert_eq!(last["exit_code"], 0);
        assert_eq!(last["success"], true);
        assert!(last["ended_at"].as_u64().unwrap() >= last["started_at"].as_u64().unwrap());

        let cleared = server.post_json("/api/profile", &json!({ "id": game_id }).to_string());
        assert_eq!(cleared.status, 200);
        let cleared_json = cleared.json();
        assert_eq!(
            cleared_json["profile"],
            json!({ "args": [], "env": {}, "working_dir": null, "proton": null })
        );
        assert_eq!(cleared_json["message"], format!("Launch options cleared for {title}."));
        let state = server.get("/api/state").json();
        assert!(state["profiles"].as_object().unwrap().is_empty());
    }

    fn write_script(dir: &std::path::Path, name: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let exe = dir.join(name);
        std::fs::write(&exe, b"#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn rescan_reports_added_removed_and_unchanged_games() {
        let server = TestServer::start();
        let custom = server.dir.join("rescan-lib");
        write_script(&custom.join("Alpha Run"), "AlphaRun.sh");
        write_script(&custom.join("Beta Run"), "BetaRun.sh");

        let added = server.post_json(
            "/api/roots",
            &json!({ "path": custom.to_string_lossy() }).to_string(),
        );
        assert_eq!(added.status, 200, "add root failed: {}", added.body);
        assert_eq!(server.get("/api/state").json()["games"].as_array().unwrap().len(), 2);

        let up_to_date = server.post_json("/api/rescan", "{}");
        assert_eq!(up_to_date.status, 200);
        let up_json = up_to_date.json();
        assert_eq!(up_json["added"], 0);
        assert_eq!(up_json["removed"], 0);
        assert_eq!(up_json["updated"], 0);
        assert_eq!(up_json["unchanged"], 2);
        assert_eq!(up_json["total"], 2);
        assert_eq!(up_json["message"], "Up to date: 2 games unchanged.");

        write_script(&custom.join("Gamma Run"), "GammaRun.sh");
        let grown = server.post_json("/api/rescan", "{}").json();
        assert_eq!(grown["added"], 1);
        assert_eq!(grown["removed"], 0);
        assert_eq!(grown["updated"], 0);
        assert_eq!(grown["unchanged"], 2);
        assert_eq!(grown["total"], 3);
        assert_eq!(grown["games"].as_array().unwrap().len(), 3);
        assert!(grown["message"].as_str().unwrap().contains("1 added, 0 removed, 0 updated"));

        std::fs::remove_file(custom.join("Gamma Run").join("GammaRun.sh")).unwrap();
        let shrunk = server.post_json("/api/rescan", "{}").json();
        assert_eq!(shrunk["added"], 0);
        assert_eq!(shrunk["removed"], 1);
        assert_eq!(shrunk["total"], 2);
        let state = server.get("/api/state").json();
        assert_eq!(state["games"].as_array().unwrap().len(), 2);
    }
}
