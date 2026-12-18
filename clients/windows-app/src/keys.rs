//! Model keys typed in the task window. They are kept in Windows Credential
//! Manager (one generic credential per variable, `Freefall/<VARIABLE>`), never
//! in a file, and handed to the brain as the environment variables it
//! already reads (`OPENROUTER_API_KEY` and so on) when the app starts it.

/// The providers the window offers: label, the brain's key variable, and
/// the planner the brain uses with that key (the brain's own per-provider
/// defaults, `STATIC_DEFAULTS` in `src/freefall/first_model.py`).
pub const PROVIDERS: [(&str, &str, &str); 5] = [
    (
        "OpenRouter",
        "OPENROUTER_API_KEY",
        "openrouter:anthropic/claude-haiku-5.5",
    ),
    ("OpenAI", "OPENAI_API_KEY", "openai:gpt-6-luna"),
    ("Anthropic (Claude)", "ANTHROPIC_API_KEY", "anthropic:claude-haiku-5-5"),
    ("Google Gemini", "GEMINI_API_KEY", "gemini:gemini-3.1-flash-lite"),
    ("DeepSeek", "DEEPSEEK_API_KEY", "deepseek:deepseek-flash"),
];

/// The brain's setting for the planner (`provider` in its config).
pub const PLANNER_ENV: &str = "FREEFALL_PROVIDER";

/// The Credential Manager entry for `variable`.
pub fn target(variable: &str) -> String {
    format!("Freefall/{variable}")
}

/// A pasted key, trimmed; an error for one that cannot be a key (empty, or
/// with spaces or line breaks inside, as from a copied sentence).
pub fn clean(key: &str) -> Result<String, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Paste the key first.".into());
    }
    if key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("That does not look like a key: it has spaces or line breaks inside.".into());
    }
    if key.len() > 1024 {
        return Err("That key is too long.".into());
    }
    Ok(key.to_string())
}

/// A key as the window may show it: the last four characters only.
pub fn masked(key: &str) -> String {
    let tail: String = key
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("saved, ends in {tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_provider_has_a_variable_the_brain_reads() {
        for (label, var, planner) in PROVIDERS {
            assert!(var.ends_with("_API_KEY"), "{label}");
            assert_eq!(target(var), format!("Freefall/{var}"));
            let vendor = var.trim_end_matches("_API_KEY").to_ascii_lowercase();
            assert!(planner.starts_with(&format!("{vendor}:")), "{label}: {planner}");
        }
        assert_eq!(
            PROVIDERS[0].1, "OPENROUTER_API_KEY",
            "the brain's default model is on OpenRouter"
        );
    }

    #[test]
    fn keys_are_trimmed_and_checked() {
        assert_eq!(clean("  sk-or-v1-abc \r\n").unwrap(), "sk-or-v1-abc");
        assert!(clean("   ").is_err());
        assert!(clean("my key is sk-123").is_err());
        assert!(clean("sk-1\n23").is_err());
        assert!(clean(&"a".repeat(2000)).is_err());
    }

    #[test]
    fn only_the_tail_is_shown() {
        assert_eq!(masked("sk-or-v1-abcdef1234"), "saved, ends in 1234");
        assert!(!masked("sk-or-v1-abcdef1234").contains("abcdef"));
        assert_eq!(masked("ab"), "saved, ends in ab");
    }
}
