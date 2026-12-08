use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Persisted application configuration, stored as JSON in `%APPDATA%`.
#[derive(Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Config {
    pub general: GeneralConfig,
    pub monitors: BTreeMap<String, MonitorConfig>,
    pub rules: RulesConfig,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GeneralConfig {
    pub autostart: bool,
    pub volume: u8,
    pub mute: bool,
    pub fps_cap: u32,
    /// Allow web wallpapers to reach the network.
    ///
    /// Off by default: a downloaded web wallpaper is untrusted code. It is
    /// config-only for now (no settings-tab control); a web view created while
    /// it is on skips the injected network guard, and resource requests are
    /// allowed immediately.
    pub network_enabled: bool,
}

impl Default for GeneralConfig {
    /// Wallpapers start muted at a moderate volume: a live wallpaper should
    /// never surprise the user with sound, and unmuting should not blast it.
    fn default() -> Self {
        Self {
            autostart: false,
            volume: 50,
            mute: true,
            fps_cap: 0,
            network_enabled: false,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct MonitorConfig {
    pub wallpaper_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RulesConfig {
    pub pause_on_fullscreen: bool,
    pub pause_on_battery: bool,
    pub pause_on_remote_desktop: bool,
    pub per_app: Vec<PerAppRule>,
}

impl Default for RulesConfig {
    fn default() -> Self {
        Self {
            pause_on_fullscreen: true,
            pause_on_battery: false,
            pause_on_remote_desktop: true,
            per_app: Vec::new(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct PerAppRule {
    pub process: String,
    pub action: RuleAction,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub enum RuleAction {
    Pause,
    Play,
}

impl Config {
    /// Location of the config file: `%APPDATA%\Orrery\config.json`.
    pub fn path() -> PathBuf {
        let appdata =
            std::env::var_os("APPDATA").unwrap_or_else(|| std::env::temp_dir().into_os_string());
        PathBuf::from(appdata).join("Orrery").join("config.json")
    }

    /// Load the config from `path`, falling back to defaults when the file is
    /// missing or cannot be parsed. A corrupt file is renamed to `<file>.bak`
    /// first so its bytes are never lost.
    pub fn load_from(path: &Path) -> Config {
        let Ok(bytes) = std::fs::read(path) else {
            return Config::default();
        };
        match serde_json::from_slice(&bytes) {
            Ok(config) => config,
            Err(_) => {
                backup_corrupt_file(path);
                Config::default()
            }
        }
    }

    /// Persist the config to `path`, replacing the file atomically.
    pub fn save_to(&self, path: &Path) -> anyhow::Result<()> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        atomic_write(path, &bytes)
    }
}

/// Append `suffix` to the full path, e.g. `config.json` -> `config.json.tmp`.
fn sibling_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Move an unparseable config aside to `<file>.bak`, replacing an older backup.
/// If the rename fails the original file stays in place, so no bytes are lost.
pub(crate) fn backup_corrupt_file(path: &Path) {
    let backup = sibling_path(path, ".bak");
    if backup.exists() {
        let _ = std::fs::remove_file(&backup);
    }
    let _ = std::fs::rename(path, backup);
}

/// Write `bytes` to `path` atomically: write a sibling temp file, then rename
/// it over the destination. Missing parent directories are created.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = sibling_path(path, ".tmp");
    std::fs::write(&tmp, bytes)?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_defaults_are_muted_at_a_moderate_volume() {
        let general = GeneralConfig::default();
        assert!(general.mute);
        assert_eq!(general.volume, 50);
    }

    #[test]
    fn network_access_starts_disabled_and_round_trips() {
        assert!(!GeneralConfig::default().network_enabled);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = Config::default();
        cfg.general.network_enabled = true;
        cfg.save_to(&path).unwrap();
        assert!(Config::load_from(&path).general.network_enabled);
    }

    #[test]
    fn missing_file_returns_default() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config::load_from(&dir.path().join("config.json"));
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn save_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = Config::default();
        cfg.rules.pause_on_fullscreen = false;
        cfg.monitors.insert(
            "\\\\.\\DISPLAY1".into(),
            MonitorConfig {
                wallpaper_id: Some("abc".into()),
            },
        );
        cfg.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path), cfg);
    }

    #[test]
    fn save_to_replaces_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = Config::default();
        cfg.save_to(&path).unwrap();
        cfg.general.volume = 7;
        cfg.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path).general.volume, 7);
        assert!(!dir.path().join("config.json.tmp").exists());
    }

    #[test]
    fn corrupt_file_is_backed_up_and_default_returned() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        std::fs::write(&path, "{ not json").unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg, Config::default());
        assert!(dir.path().join("config.json.bak").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("config.json.bak")).unwrap(),
            "{ not json"
        );
    }

    #[test]
    fn unicode_path_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("วอลเปเปอร์").join("config.json");
        let mut cfg = Config::default();
        cfg.general.volume = 42;
        cfg.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path), cfg);
    }
}
