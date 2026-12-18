//! What the app remembers between launches: the last mode, the app named for
//! Private mode, the shortcut and how long a task may run. Kept next to the
//! clients' consent file, in `~/.freefall/windows-app.json`. A missing or
//! unreadable file means the defaults; nothing here is secret.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const FILE: &str = "windows-app.json";

/// The modes the task window offers, in its list order. Drive moves the
/// real pointer and types; the app asks before every drive task.
pub const MODES: [(&str, &str); 4] = [
    ("dry-run", "Dry run: show what it would do, click nothing"),
    ("guide", "Guide: point, draw and explain, never act"),
    ("background", "Background: act inside one app only"),
    ("drive", "Drive: uses your mouse and keyboard (asks first)"),
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// One of [`MODES`]' names.
    pub mode: String,
    /// The executable name Private mode binds to (`notepad`); empty for full
    /// screen. Background mode needs one.
    pub private_app: String,
    /// The shortcut that opens the task window, as `Ctrl+Space`.
    pub hotkey: String,
    /// How long one task may run before the app gives up on it.
    pub seconds: u64,
    /// The planner the brain uses (`provider:model`), set when a key is
    /// saved; empty for the brain's own choice.
    pub planner: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mode: "dry-run".into(),
            private_app: String::new(),
            hotkey: "Ctrl+Space".into(),
            seconds: 120,
            planner: String::new(),
        }
    }
}

impl Settings {
    /// The list position of the mode; an unknown mode is the first, dry run.
    pub fn mode_index(&self) -> usize {
        MODES.iter().position(|(name, _)| *name == self.mode).unwrap_or(0)
    }

    pub fn set_mode_index(&mut self, i: usize) {
        self.mode = MODES.get(i).unwrap_or(&MODES[0]).0.into();
    }
}

/// `~/.freefall/windows-app.json`, the folder the consent file lives in.
pub fn default_path() -> Option<PathBuf> {
    Some(freefall_client_core::consent::default_path()?.parent()?.join(FILE))
}

/// The settings at `path`; the defaults when there is none or it does not parse.
pub fn load(path: Option<&Path>) -> Settings {
    path.and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(path: Option<&Path>, s: &Settings) -> Result<(), String> {
    let Some(path) = path else { return Ok(()) };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot keep the settings in {}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(s).expect("settings serialize");
    std::fs::write(path, text).map_err(|e| format!("cannot keep the settings in {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("freefall-app-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join(FILE)
    }

    #[test]
    fn defaults_are_the_safe_ones() {
        let s = Settings::default();
        assert_eq!(s.mode, "dry-run");
        assert_eq!(s.hotkey, "Ctrl+Space");
        assert!(s.private_app.is_empty(), "full screen until an app is named");
    }

    #[test]
    fn missing_or_broken_files_mean_defaults() {
        let path = temp("broken");
        assert_eq!(load(Some(&path)), Settings::default());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(load(Some(&path)), Settings::default());
        assert_eq!(load(None), Settings::default());
    }

    #[test]
    fn saved_settings_come_back_and_unknown_fields_default() {
        let path = temp("roundtrip");
        let mut s = Settings::default();
        s.set_mode_index(2);
        s.private_app = "notepad".into();
        save(Some(&path), &s).unwrap();
        assert_eq!(load(Some(&path)), s);
        std::fs::write(&path, r#"{"mode":"guide"}"#).unwrap();
        let partial = load(Some(&path));
        assert_eq!(partial.mode, "guide");
        assert_eq!(partial.hotkey, "Ctrl+Space");
    }

    #[test]
    fn unknown_modes_fall_back_to_dry_run() {
        let s = Settings {
            mode: "teleport".into(),
            ..Settings::default()
        };
        assert_eq!(s.mode_index(), 0);
        let drive = Settings {
            mode: "drive".into(),
            ..Settings::default()
        };
        assert_eq!(drive.mode_index(), 3);
        let mut t = Settings::default();
        t.set_mode_index(99);
        assert_eq!(t.mode, "dry-run");
    }

    #[test]
    fn the_file_sits_next_to_the_consent_file() {
        if let (Some(app), Some(consent)) = (default_path(), freefall_client_core::consent::default_path()) {
            assert_eq!(app.parent(), consent.parent());
        }
    }
}
