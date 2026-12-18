//! One task from the task window: its run arguments, the consent question
//! as a dialog shows it, and the session's lines as the window shows them.

use freefall_client_core::runner::{self, Args};

use crate::settings::Settings;

/// The run arguments for `text` with the window's settings, checked by the
/// same rules as the terminal client's command line (background needs an
/// app, a request needs text, drive is refused).
pub fn args(s: &Settings, text: &str, brain: &str) -> Result<Args, String> {
    // The headless binaries refuse drive (they have no one to ask); the app
    // asks in a dialog before the run (`drive_question`), so it checks the
    // rest as a dry run and then sets drive.
    let drive = s.mode == "drive";
    let checked = Settings {
        mode: if drive { "dry-run".into() } else { s.mode.clone() },
        ..s.clone()
    };
    let mut a = checked_args(&checked, text, brain)?;
    if drive {
        a.mode = freefall_client_core::protocol::Mode::Drive;
    }
    Ok(a)
}

/// The question asked before every drive task.
pub fn drive_question(a: &Args) -> String {
    let scope = match &a.private {
        Some(name) => format!("only inside {name}"),
        None => "anywhere on your screen".into(),
    };
    format!(
        "Drive mode: Freefall will move your mouse and type with your keyboard, {scope}, to do:\n\n\"{}\"\n\n\
         Sends, deletes, purchases and payments are still refused. Touching the mouse or keyboard pauses it; \
         Esc twice or Stop ends it.\n\nLet Freefall drive?",
        a.text.as_deref().unwrap_or_default()
    )
}

fn checked_args(s: &Settings, text: &str, brain: &str) -> Result<Args, String> {
    let mut argv = vec![
        "--brain".to_string(),
        brain.to_string(),
        "--text".into(),
        text.trim().to_string(),
        "--mode".into(),
        s.mode.clone(),
        "--seconds".into(),
        s.seconds.max(1).to_string(),
    ];
    let app = s.private_app.trim();
    if !app.is_empty() {
        argv.extend(["--private".to_string(), app.to_string()]);
    }
    runner::parse_args(&argv).map_err(|e| {
        if e.contains("--private") {
            "Background mode acts inside one app: type its name in the App box, for example notepad.".into()
        } else if e.contains("--text") {
            "Type what you want Freefall to do first.".into()
        } else {
            e
        }
    })
}

/// What is shared and how to stop, said once the user accepted.
pub fn disclosure(a: &Args) -> String {
    let what = match &a.private {
        Some(name) => format!("only the windows of {name} (Private mode)"),
        None => "your full screen".into(),
    };
    format!(
        "Freefall is sharing {what} until this task ends. Windows draws a yellow border around what is shared. \
         Press Esc twice or click Stop to stop everything."
    )
}

/// The consent gate's question, as a Yes/No dialog asks it: the terminal's
/// "Press Enter to accept" tail is replaced.
pub fn consent_question(terminal_question: &str) -> String {
    let body = match terminal_question.find(" Press Enter") {
        Some(i) => &terminal_question[..i],
        None => terminal_question,
    };
    format!("{body}\n\nAccept and start?")
}

/// The question for one confirmation the brain asks before a step.
pub fn confirm_question(summary: &str) -> String {
    format!("Freefall asks before this step:\n\n{summary}\n\nAllow it?")
}

/// The answer the consent gate reads for a dialog button.
pub fn consent_answer(yes: bool) -> Option<String> {
    Some(if yes { "y" } else { "n" }.to_string())
}

/// A session line as the task window shows it.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    /// What Freefall said to the user.
    Reply(String),
    /// Everything else (results, log, consent), shown smaller.
    Detail(String),
}

pub fn classify(line: &str) -> Line {
    match line.strip_prefix("say: ") {
        Some(reply) => Line::Reply(reply.to_string()),
        None => Line::Detail(line.to_string()),
    }
}

/// The status line after a task.
pub fn outcome(result: &Result<(), String>) -> String {
    match result {
        Ok(()) => "Done.".into(),
        Err(e) if e.starts_with(freefall_client_core::session::ANOTHER_FREEFALL) => {
            "Another Freefall is running: close it first.".into()
        }
        Err(e) => format!("Stopped: {}", e.lines().next().unwrap_or(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::protocol::Mode;

    const BRAIN: &str = "ws://127.0.0.1:8765/v1/session";

    #[test]
    fn dry_run_full_screen_by_default() {
        let a = args(&Settings::default(), "  open the downloads folder ", BRAIN).unwrap();
        assert_eq!(a.mode, Mode::DryRun);
        assert_eq!(a.text.as_deref(), Some("open the downloads folder"));
        assert_eq!(a.private, None);
        assert!(!a.yes, "the dialog asks; nothing is accepted for the user");
        assert!(!a.fake);
        assert_eq!(a.seconds, 120);
    }

    #[test]
    fn background_needs_an_app() {
        let mut s = Settings {
            mode: "background".into(),
            ..Settings::default()
        };
        let e = args(&s, "type hello", BRAIN).unwrap_err();
        assert!(e.contains("App box"), "{e}");
        s.private_app = " notepad ".into();
        let a = args(&s, "type hello", BRAIN).unwrap();
        assert_eq!(a.mode, Mode::Background);
        assert_eq!(a.private.as_deref(), Some("notepad"));
    }

    #[test]
    fn empty_requests_are_refused() {
        assert!(
            args(&Settings::default(), "   ", BRAIN)
                .unwrap_err()
                .contains("Type what")
        );
    }

    #[test]
    fn drive_is_set_after_the_other_checks() {
        let drive = Settings {
            mode: "drive".into(),
            ..Settings::default()
        };
        let a = args(&drive, "open notepad", BRAIN).unwrap();
        assert_eq!(a.mode, Mode::Drive);
        assert!(args(&drive, "  ", BRAIN).is_err(), "an empty request is still refused");
        let q = drive_question(&a);
        assert!(q.contains("open notepad"));
        assert!(q.contains("anywhere on your screen"));
        assert!(q.contains("Esc twice"));
        let bound = Settings {
            private_app: "notepad".into(),
            ..drive
        };
        assert!(drive_question(&args(&bound, "type hi", BRAIN).unwrap()).contains("only inside notepad"));
    }

    #[test]
    fn guide_mode_and_seconds() {
        let s = Settings {
            mode: "guide".into(),
            seconds: 0,
            ..Settings::default()
        };
        let a = args(&s, "where is wifi", BRAIN).unwrap();
        assert_eq!(a.mode, Mode::Guide);
        assert_eq!(a.seconds, 1, "never zero: the runner would give up at once");
    }

    #[test]
    fn the_dialog_asks_yes_or_no() {
        let q = "Freefall sends your screen ... to OpenAI, while this run lasts. No screen is sent before you accept. \
                 Press Enter to accept, or type n and Enter to stop: ";
        let d = consent_question(q);
        assert!(d.contains("to OpenAI"));
        assert!(d.contains("No screen is sent before you accept."));
        assert!(!d.contains("Press Enter"));
        assert!(d.ends_with("Accept and start?"));
        assert_eq!(consent_answer(true).as_deref(), Some("y"));
        assert_eq!(consent_answer(false).as_deref(), Some("n"));
    }

    #[test]
    fn the_answers_reach_the_real_gate() {
        let dir = std::env::temp_dir().join(format!("freefall-app-consent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("client-consent.json");
        let recipients = vec!["OpenAI".to_string()];
        let mut sink = |_: String| {};
        let mut no = freefall_client_core::consent::Gate::new(
            Some(path.clone()),
            false,
            Box::new(|q| {
                assert!(q.contains("OpenAI"));
                consent_answer(false)
            }),
        );
        assert!(no.check(&recipients, &mut sink).is_err(), "No sends nothing");
        let mut yes =
            freefall_client_core::consent::Gate::new(Some(path.clone()), false, Box::new(|_| consent_answer(true)));
        assert!(yes.check(&recipients, &mut sink).is_ok());
        let mut again = freefall_client_core::consent::Gate::new(
            Some(path),
            false,
            Box::new(|_| panic!("accepted recipients are not asked again")),
        );
        assert!(again.check(&recipients, &mut sink).is_ok());
    }

    #[test]
    fn confirmations_name_the_step() {
        let q = confirm_question("press return (the focused element is unknown)");
        assert!(q.contains("press return (the focused element is unknown)"));
        assert!(q.ends_with("Allow it?"));
    }

    #[test]
    fn replies_and_details() {
        assert_eq!(
            classify("say: Done, the folder is open."),
            Line::Reply("Done, the folder is open.".into())
        );
        assert_eq!(classify("c1 ok=true "), Line::Detail("c1 ok=true ".into()));
    }

    #[test]
    fn outcomes() {
        assert_eq!(outcome(&Ok(())), "Done.");
        assert_eq!(
            outcome(&Err("no screen sent: you did not accept\nmore".into())),
            "Stopped: no screen sent: you did not accept"
        );
        let other = format!("{}: x", freefall_client_core::session::ANOTHER_FREEFALL);
        assert!(outcome(&Err(other)).contains("Another Freefall"));
    }

    #[test]
    fn the_disclosure_names_what_is_shared_and_how_to_stop() {
        let a = args(&Settings::default(), "x", BRAIN).unwrap();
        assert!(disclosure(&a).contains("full screen"));
        assert!(disclosure(&a).contains("Stop"));
    }
}
