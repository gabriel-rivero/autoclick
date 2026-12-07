//! Persistent settings under `%APPDATA%\autoclick`, plus a log file.
//!
//! There is no console in release builds, so nothing here may `println!`: a
//! message that would have gone to stdout goes to `autoclick.log` instead.

use std::fs;
use std::io::Write;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::Macro;

/// Bump when the schema changes in a way that needs migration.
pub const CONFIG_VERSION: u32 = 1;

/// Everything that survives a restart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub version: u32,
    pub hotkey_toggle: String,
    pub hotkey_stop: String,
    pub lead_in_secs: u32,
    pub loop_delay_ms: u64,
    pub macros: Vec<Macro>,
    pub window_pos: [f32; 2],
}

impl Default for Config {
    fn default() -> Self {
        let default_macro = Macro::default();
        Self {
            version: CONFIG_VERSION,
            hotkey_toggle: "F5".to_string(),
            hotkey_stop: "F6".to_string(),
            lead_in_secs: 3,
            loop_delay_ms: default_macro.loop_delay_ms,
            macros: vec![default_macro],
            window_pos: [40.0, 40.0],
        }
    }
}

impl Config {
    /// The macro the HUD runs. The MVP has exactly one.
    pub fn active_macro(&self) -> Macro {
        self.macros.first().cloned().unwrap_or_default()
    }

    /// Load the config. A missing file is the default; a corrupt or
    /// unknown-version file is logged and replaced by the default rather than
    /// failing startup.
    pub fn load() -> Config {
        let path = config_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Config::default(),
            Err(error) => {
                log_line(&format!("config read failed: {error}"));
                return Config::default();
            }
        };
        match serde_json::from_str::<Config>(&text) {
            Ok(config) if config.version == CONFIG_VERSION => config,
            Ok(config) => {
                log_line(&format!("config version {} unsupported, using defaults", config.version));
                Config::default()
            }
            Err(error) => {
                log_line(&format!("config parse failed: {error}"));
                Config::default()
            }
        }
    }

    /// Write the config. Errors are logged, never propagated to the UI.
    pub fn save(&self) {
        let path = config_path();
        if let Some(parent) = path.parent() {
            if let Err(error) = fs::create_dir_all(parent) {
                log_line(&format!("config dir failed: {error}"));
                return;
            }
        }
        match serde_json::to_string_pretty(self) {
            Ok(text) => {
                if let Err(error) = fs::write(&path, text) {
                    log_line(&format!("config write failed: {error}"));
                }
            }
            Err(error) => log_line(&format!("config serialize failed: {error}")),
        }
    }
}

/// `%APPDATA%\autoclick`, or `.` when the variable is unset.
pub fn data_dir() -> PathBuf {
    match std::env::var_os("APPDATA") {
        Some(base) => PathBuf::from(base).join("autoclick"),
        None => PathBuf::from("."),
    }
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

pub fn log_path() -> PathBuf {
    data_dir().join("autoclick.log")
}

/// Append one line to the log. Silently does nothing if the file cannot be
/// opened: logging must never take the app down.
pub fn log_line(message: &str) {
    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{message}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_config_has_one_run_of_the_default_macro() {
        let config = Config::default();
        assert_eq!(config.version, CONFIG_VERSION);
        assert_eq!(config.macros.len(), 1);
        assert_eq!(config.active_macro(), Macro::default());
        assert_eq!(config.hotkey_toggle, "F5");
        assert_eq!(config.hotkey_stop, "F6");
    }

    #[test]
    fn a_config_round_trips_through_json() {
        let config = Config::default();
        let json = serde_json::to_string(&config).expect("serialize");
        let back: Config = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(config, back);
    }

    #[test]
    fn an_active_macro_falls_back_to_the_default_when_none_are_listed() {
        let mut config = Config::default();
        config.macros.clear();
        assert_eq!(config.active_macro(), Macro::default());
    }
}
