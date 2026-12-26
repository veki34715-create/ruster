use std::fs;
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 5;
const SKIP_DIR_PREFIXES: &[&str] = &[
    "_commonredist",
    "redist",
    "redistributable",
    "support",
    "engine",
    "tools",
    "uninstall",
    "crashreport",
    "easyanticheat",
    "battleye",
    "directx",
    "dotnet",
    "steam_settings",
    "__installer",
    "installers",
];
const SKIP_DIR_NAMES: &[&str] = &["saves", "userdata", "node_modules", "locales", "cache", "logs"];
const BAD_EXTENSIONS: &[&str] = &[
    "so", "dll", "dylib", "a", "o", "pak", "dat", "bin", "debug", "pdb", "config", "json", "txt",
    "md", "ini", "xml", "log", "xp3", "pck", "rpa", "asset", "assets", "bundle", "resources",
    "ress", "bytes", "uasset", "umap", "locres", "ico", "png", "jpg", "jpeg", "bmp", "dds", "ttf",
    "otf", "wav", "ogg", "mp3", "mp4", "webm", "url", "lnk", "desktop", "jar", "class",
];
const SKIP_EXE_PREFIXES: &[&str] = &[
    "unins",
    "uninstall",
    "setup",
    "install",
    "vc_redist",
    "vcredist",
    "dxsetup",
    "dxwebsetup",
    "crashreport",
    "crashhandler",
    "crashsender",
    "crashpad",
    "eac_",
    "easyanticheat",
    "battleye",
    "beservice",
    "touchup",
    "dotnet",
    "oalinst",
    "physx",
    "cleanup",
    "helper_service",
    "unitycrashhandler",
    "ue4prereqsetup",
    "ueprereqsetup",
];
const SKIP_EXE_PARTS: &[&str] = &[
    "crashhandler",
    "crashreport",
    "easyanticheat",
    "battleye",
    "vc_redist",
    "vcredist",
    "dxsetup",
    "dxwebsetup",
    "oalinst",
    "dotnet",
    "unins",
];
const PENALTY_WORDS: &[&str] = &[
    "launcher",
    "config",
    "server",
    "dedicated",
    "editor",
    "benchmark",
    "test",
    "crash",
    "helper",
    "service",
    "updater",
    "repair",
    "bootstrap",
];

const LOW_PRIORITY_EXTENSIONS: &[&str] = &["sh", "bat", "cmd", "py", "ps1"];

pub fn find_executable(install_dir: &Path, title: &str) -> Option<PathBuf> {
    find_executable_with_hint(install_dir, title, None)
}

pub fn find_executable_with_hint(
    install_dir: &Path,
    title: &str,
    hint: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(hint) = hint {
        let resolved = if hint.is_absolute() {
            hint.to_path_buf()
        } else {
            install_dir.join(hint)
        };
        if resolved.is_file() && is_executable_candidate(&resolved) {
            return Some(resolved.canonicalize().unwrap_or(resolved));
        }
    }

    let normalized_title = normalize(title);
    let mut best: Option<(i64, PathBuf)> = None;
    walk_candidates(install_dir, 0, &mut |path| {
        let relative = path.strip_prefix(install_dir).unwrap_or(path);
        let score = score_candidate(path, relative, &normalized_title, title);
        let replace = match &best {
            None => true,
            Some((best_score, best_path)) => {
                score > *best_score || (score == *best_score && path < best_path)
            }
        };
        if replace {
            best = Some((score, path.to_path_buf()));
        }
    });
    best.map(|(_, path)| path)
}

pub fn is_executable_candidate(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(_) => return false,
    };
    if !meta.is_file() || name.starts_with('.') {
        return false;
    }
    let lower = name.to_lowercase();
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_lowercase())
        .unwrap_or_default();

    if ext == "exe" {
        return !is_skipped_exe_name(&lower);
    }
    if BAD_EXTENSIONS.iter().any(|bad| *bad == ext) {
        return false;
    }
    if name.contains(" - ") || lower.ends_with(".so") || lower.contains(".so.") {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return false;
        }
        if SKIP_EXE_PREFIXES
            .iter()
            .any(|prefix| lower.starts_with(prefix) && ext != "sh")
        {
            return false;
        }
        if lower.starts_with("unins") || lower.starts_with("uninstall") {
            return false;
        }
        true
    }
    #[cfg(not(unix))]
    {
        let _ = ext;
        false
    }
}

fn is_skipped_exe_name(lower: &str) -> bool {
    SKIP_EXE_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
        || SKIP_EXE_PARTS.iter().any(|part| lower.contains(part))
}

fn walk_candidates(dir: &Path, depth: usize, visit: &mut impl FnMut(&Path)) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if name.starts_with('.') || is_skipped_dir(&name) {
                continue;
            }
            walk_candidates(&path, depth + 1, visit);
        } else if file_type.is_file() && is_executable_candidate(&path) {
            visit(&path);
        }
    }
}

fn is_skipped_dir(lower: &str) -> bool {
    SKIP_DIR_NAMES.contains(&lower)
        || SKIP_DIR_PREFIXES
            .iter()
            .any(|prefix| lower.starts_with(prefix))
        || lower.contains("redistributable")
        || lower.contains("crashreport")
}

fn score_candidate(path: &Path, relative: &Path, normalized_title: &str, title: &str) -> i64 {
    let mut score: i64 = 100;
    let depth = relative.components().count().saturating_sub(1) as i64;
    score -= depth.min(8) * 14;

    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let normalized_stem = normalize(&stem);
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_lowercase())
        .unwrap_or_default();

    if !normalized_stem.is_empty() && !normalized_title.is_empty() {
        if normalized_stem == normalized_title {
            score += 90;
        } else if normalized_stem.starts_with(normalized_title)
            || normalized_title.starts_with(&normalized_stem) && normalized_stem.len() >= 3
        {
            score += 52;
        } else if normalized_stem.contains(normalized_title)
            || normalized_title.contains(&normalized_stem) && normalized_stem.len() >= 3
        {
            score += 38;
        } else {
            score += token_overlap(&normalized_stem, normalized_title) * 10;
        }
    }

    let size = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    score += ((size / (8 * 1024 * 1024)).min(20)) as i64 * 2;
    if size >= 40 * 1024 * 1024 {
        score += 12;
    } else if size >= 4 * 1024 * 1024 {
        score += 5;
    } else if size == 0 {
        score -= 6;
    }

    let rel_lower = relative.to_string_lossy().replace('\\', "/").to_lowercase();
    if rel_lower.contains("shipping") {
        score += 14;
    }
    if rel_lower.contains("binaries/win64") || rel_lower.contains("bin/x64") || rel_lower.contains("bin64") {
        score += 10;
    } else if rel_lower.contains("win64") || rel_lower.contains("win32") || rel_lower.contains("x64") {
        score += 6;
    }
    if normalized_stem == "game" || normalized_stem.starts_with("game-") {
        score += 8;
    }
    if ext == "exe" {
        score += 6;
    }
    if LOW_PRIORITY_EXTENSIONS.contains(&ext.as_str()) {
        score -= 12;
    }
    let _ = title;
    for word in PENALTY_WORDS {
        if file_name.contains(word) {
            score -= 34;
        }
    }
    score
}

fn token_overlap(stem: &str, title: &str) -> i64 {
    if title.len() < 4 {
        return 0;
    }
    let mut shared = 0i64;
    let mut start = 0usize;
    let bytes = title.as_bytes();
    for end in 0..=bytes.len() {
        if end == bytes.len() || !bytes[end].is_ascii_alphanumeric() {
            if end - start >= 3 && stem.contains(&title[start..end]) {
                shared += 1;
            }
            start = end + 1;
        }
    }
    shared.min(3)
}

fn normalize(input: &str) -> String {
    input
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn dir_size(path: &Path) -> u64 {
    dir_size_at(path, 0)
}

fn dir_size_at(path: &Path, depth: usize) -> u64 {
    if depth > 8 {
        return 0;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.filter_map(Result::ok) {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_file() {
            if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        } else if file_type.is_dir() {
            total = total.saturating_add(dir_size_at(&entry.path(), depth + 1));
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "ruster-exec-test-{}-{name}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file(path: &Path, bytes: &[u8], executable: bool) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
        #[cfg(unix)]
        if executable {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn prefers_title_match_over_helpers_and_uninstallers() {
        let dir = temp_dir("match");
        write_file(&dir.join("Neon Drift.exe"), b"MZlarge-game-binary", false);
        write_file(&dir.join("UnityCrashHandler64.exe"), b"MZcrash", false);
        write_file(&dir.join("unins000.exe"), b"MZuninstaller", false);
        write_file(&dir.join("Redist").join("vc_redist.x64.exe"), b"MZredist", false);
        let found = find_executable(&dir, "Neon Drift").unwrap();
        assert_eq!(found, dir.join("Neon Drift.exe"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_unity_and_unreal_style_layouts() {
        let unity = temp_dir("unity");
        write_file(&unity.join("Driftwood.exe"), b"MZ", false);
        write_file(&unity.join("Driftwood_Data").join("Managed").join("Assembly-CSharp.dll"), b"x", false);
        assert_eq!(find_executable(&unity, "Driftwood"), Some(unity.join("Driftwood.exe")));

        let unreal = temp_dir("unreal");
        write_file(
            &unreal.join("Atlas").join("Binaries").join("Win64").join("Atlas-Win64-Shipping.exe"),
            &vec![b'M'; 2048],
            false,
        );
        write_file(&unreal.join("Atlas").join("Binaries").join("Win64").join("Atlas-Win64-Shipping.pdb"), b"x", false);
        let found = find_executable(&unreal, "Atlas").unwrap();
        assert!(found.ends_with("Atlas-Win64-Shipping.exe"));
        let _ = fs::remove_dir_all(&unity);
        let _ = fs::remove_dir_all(&unreal);
    }

    #[test]
    fn finds_native_binary_in_bin_folder_on_unix() {
        let dir = temp_dir("native");
        write_file(&dir.join("bin").join("x64").join("signal"), b"#!/bin/sh\n", true);
        let found = find_executable(&dir, "Signal").unwrap();
        assert!(found.ends_with("bin/x64/signal"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hint_wins_and_dir_size_adds_files() {
        let dir = temp_dir("hint");
        write_file(&dir.join("First.exe"), b"MZ1", false);
        write_file(&dir.join("Tools").join("Custom.exe"), b"MZ2", false);
        let hint = Path::new("Tools").join("Custom.exe");
        let found = find_executable_with_hint(&dir, "First", Some(&hint)).unwrap();
        assert!(found.ends_with("Tools/Custom.exe"));
        write_file(&dir.join("data").join("pack.dat"), &[0u8; 100], false);
        assert!(dir_size(&dir) >= 100 + 3 + 3);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_helpers_and_non_candidates() {
        assert!(!is_executable_candidate(Path::new("unins000.exe")));
        assert!(!is_executable_candidate(Path::new("UnityCrashHandler64.exe")));
        assert!(!is_executable_candidate(Path::new("game.dll")));
        assert!(!is_executable_candidate(Path::new(".hidden.exe")));
        assert!(!is_executable_candidate(Path::new("notes.txt")));
    }
}
