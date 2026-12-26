use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Store {
    Steam,
    Epic,
    Gog,
    Itch,
    Ea,
    Ubisoft,
    Battlenet,
    Xbox,
    Lutris,
    Local,
}

impl Store {
    pub fn as_str(self) -> &'static str {
        match self {
            Store::Steam => "steam",
            Store::Epic => "epic",
            Store::Gog => "gog",
            Store::Itch => "itch",
            Store::Ea => "ea",
            Store::Ubisoft => "ubisoft",
            Store::Battlenet => "battlenet",
            Store::Xbox => "xbox",
            Store::Lutris => "lutris",
            Store::Local => "local",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Store::Steam => "Steam",
            Store::Epic => "Epic Games",
            Store::Gog => "GOG",
            Store::Itch => "itch.io",
            Store::Ea => "EA App",
            Store::Ubisoft => "Ubisoft Connect",
            Store::Battlenet => "Battle.net",
            Store::Xbox => "Xbox",
            Store::Lutris => "Lutris",
            Store::Local => "Local",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LaunchKind {
    #[default]
    Direct,
    Proton,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Game {
    pub id: String,
    pub title: String,
    pub store: Store,
    #[serde(default)]
    pub app_id: Option<String>,
    pub install_dir: PathBuf,
    pub executable: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub launch_kind: LaunchKind,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub needs_executable: bool,
}

impl Game {
    pub fn has_executable(&self) -> bool {
        !self.needs_executable && !self.executable.as_os_str().is_empty()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LibraryRoot {
    pub store: Store,
    pub path: PathBuf,
    #[serde(default)]
    pub game_count: usize,
    #[serde(default)]
    pub source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunningGame {
    pub game_id: String,
    pub title: String,
    pub pid: u32,
    pub executable: PathBuf,
    pub started_at: u64,
    pub running: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LaunchProfile {
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub working_dir: Option<PathBuf>,
    #[serde(default)]
    pub proton: Option<PathBuf>,
}

impl LaunchProfile {
    pub fn is_empty(&self) -> bool {
        self.args.is_empty()
            && self.env.is_empty()
            && self.working_dir.is_none()
            && self.proton.is_none()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LaunchRecord {
    pub game_id: String,
    pub title: String,
    pub pid: u32,
    pub started_at: u64,
    pub ended_at: u64,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub success: bool,
}

pub const MAX_HISTORY: usize = 60;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Config {
    #[serde(default)]
    pub custom_roots: Vec<PathBuf>,
    #[serde(default)]
    pub overrides: BTreeMap<String, PathBuf>,
    #[serde(default)]
    pub hidden_ids: Vec<String>,
    #[serde(default)]
    pub profiles: BTreeMap<String, LaunchProfile>,
    #[serde(default)]
    pub history: Vec<LaunchRecord>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Library {
    #[serde(default)]
    pub games: Vec<Game>,
    #[serde(default)]
    pub roots: Vec<LibraryRoot>,
    #[serde(default)]
    pub imported_at: Option<u64>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn fnv1a_hex(input: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in input.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

pub fn game_id(store: Store, key: &str) -> String {
    format!("{}-{}", store.as_str(), fnv1a_hex(key))
}

pub fn launch_kind_for_executable(path: &Path) -> LaunchKind {
    let has_exe_extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);

    let mut magic = [0u8; 2];
    let has_pe_header = File::open(path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .map(|_| &magic == b"MZ")
        .unwrap_or(false);

    if cfg!(target_os = "linux") && (has_exe_extension || has_pe_header) {
        LaunchKind::Proton
    } else {
        LaunchKind::Direct
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_ids_are_stable_and_store_scoped() {
        let a = game_id(Store::Steam, "app:620");
        let b = game_id(Store::Steam, "app:620");
        let c = game_id(Store::Epic, "app:620");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.starts_with("steam-"));
    }

    #[test]
    fn pe_files_need_proton_only_on_linux() {
        let dir = std::env::temp_dir().join(format!("ruster-model-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Portal2.exe");
        std::fs::write(&exe, b"MZfake").unwrap();
        let expected = if cfg!(target_os = "linux") {
            LaunchKind::Proton
        } else {
            LaunchKind::Direct
        };
        assert_eq!(launch_kind_for_executable(&exe), expected);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
