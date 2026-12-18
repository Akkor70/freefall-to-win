//! `open "name"` on Windows: what may be opened, decided OS-neutrally and
//! tested on any OS; `win::input` hands the result to ShellExecuteW.
//!
//! Only three things open, and nothing else runs: a web link (http or
//! https), a folder that exists (a path, or a known folder such as
//! Downloads), or an app by its bare name (`notepad`, `calc`, `mspaint`),
//! which Windows finds the way the Run box does (App Paths, then PATH). A
//! name with arguments, shell characters, a path to a program, or a script
//! extension is refused: `open` starts apps, it does not run commands.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Launch {
    Url(String),
    Folder(PathBuf),
    App(String),
}

const SCRIPTS: [&str; 14] = [
    "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "msi", "scr", "lnk",
];

/// Folder names the planner may say, under the user's profile.
const KNOWN_FOLDERS: [(&str, &str); 7] = [
    ("downloads", "Downloads"),
    ("documents", "Documents"),
    ("desktop", "Desktop"),
    ("pictures", "Pictures"),
    ("music", "Music"),
    ("videos", "Videos"),
    ("home", ""),
];

/// What `target` opens. `profile`: the user's profile folder;
/// `is_dir`: whether a path is an existing folder.
pub fn classify(target: &str, profile: Option<&Path>, is_dir: &dyn Fn(&Path) -> bool) -> Result<Launch, String> {
    let t = target.trim();
    if t.is_empty() || t.chars().any(|c| c.is_control()) {
        return Err("bad_command: open needs an app, folder or link".into());
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        if t.chars().any(|c| c.is_whitespace() || c == '"') {
            return Err("bad_command: a link with spaces or quotes".into());
        }
        return Ok(Launch::Url(t.to_string()));
    }
    if let Some((_, sub)) = KNOWN_FOLDERS.iter().find(|(name, _)| *name == lower)
        && let Some(home) = profile
    {
        let dir = if sub.is_empty() {
            home.to_path_buf()
        } else {
            home.join(sub)
        };
        if is_dir(&dir) {
            return Ok(Launch::Folder(dir));
        }
    }
    if t.contains(['\\', '/', ':']) {
        let path = PathBuf::from(t);
        return if is_dir(&path) {
            Ok(Launch::Folder(path))
        } else {
            Err("bad_command: open takes a folder path, an app name or a link, not a file or program path".into())
        };
    }
    if t.chars()
        .any(|c| !(c.is_alphanumeric() || matches!(c, ' ' | '.' | '-' | '_')))
    {
        return Err("bad_command: an app name has letters, digits, spaces, dots and dashes only".into());
    }
    if t.split_whitespace().skip(1).any(|w| w.starts_with('-')) {
        return Err("bad_command: open starts an app without arguments".into());
    }
    if let Some((_, ext)) = lower.rsplit_once('.')
        && SCRIPTS.contains(&ext)
    {
        return Err(format!("bad_command: open does not run .{ext} files"));
    }
    Ok(Launch::App(t.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(p: &Path) -> bool {
        let s = p.to_string_lossy().replace('\\', "/");
        s == "C:/Users/me" || s == "C:/Users/me/Downloads" || s == "D:/Work"
    }

    fn c(t: &str) -> Result<Launch, String> {
        classify(t, Some(Path::new("C:/Users/me")), &dirs)
    }

    #[test]
    fn apps_by_bare_name() {
        assert_eq!(c("notepad").unwrap(), Launch::App("notepad".into()));
        assert_eq!(c(" Notepad.exe ").unwrap(), Launch::App("Notepad.exe".into()));
        assert_eq!(c("calc").unwrap(), Launch::App("calc".into()));
    }

    #[test]
    fn links_and_folders() {
        assert_eq!(
            c("https://example.com/a?b=1").unwrap(),
            Launch::Url("https://example.com/a?b=1".into())
        );
        assert!(c("https://example.com/a b").is_err());
        assert_eq!(
            c("Downloads").unwrap(),
            Launch::Folder(PathBuf::from("C:/Users/me").join("Downloads"))
        );
        assert_eq!(c("home").unwrap(), Launch::Folder(PathBuf::from("C:/Users/me")));
        assert_eq!(c("D:/Work").unwrap(), Launch::Folder(PathBuf::from("D:/Work")));
    }

    #[test]
    fn commands_programs_and_scripts_are_refused() {
        for bad in [
            "cmd /c del x",
            "notepad & calc",
            "powershell -enc AAA",
            "C:/Windows/System32/cmd.exe",
            "D:/Work/run.bat",
            "evil.bat",
            "setup.msi",
            "x.ps1",
            "file:///C:/x",
            "%COMSPEC%",
            "",
            "   ",
            "a\nb",
        ] {
            assert!(c(bad).is_err(), "{bad:?} must be refused");
        }
    }
}
