//! The shortcut that opens the task window, written as `Ctrl+Space` in the
//! settings and registered with `RegisterHotKey`.

/// RegisterHotKey's modifier flags.
pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
/// Holding the keys does not repeat the shortcut.
pub const MOD_NOREPEAT: u32 = 0x4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    /// MOD_* flags, without MOD_NOREPEAT.
    pub modifiers: u32,
    /// The virtual-key code.
    pub vk: u32,
}

impl Hotkey {
    /// The flags for RegisterHotKey.
    pub fn register_flags(&self) -> u32 {
        self.modifiers | MOD_NOREPEAT
    }
}

/// `Ctrl+Space`, `Ctrl+Alt+F`, `Win+Shift+F9`: modifiers then one key,
/// case and spaces ignored. A shortcut needs at least one modifier, so a
/// plain key keeps working in every other app.
pub fn parse(text: &str) -> Result<Hotkey, String> {
    let parts: Vec<String> = text.split('+').map(|p| p.trim().to_ascii_lowercase()).collect();
    let Some((key, mods)) = parts.split_last() else {
        return Err("empty shortcut".into());
    };
    let mut modifiers = 0;
    for m in mods {
        modifiers |= match m.as_str() {
            "ctrl" | "control" => MOD_CONTROL,
            "alt" => MOD_ALT,
            "shift" => MOD_SHIFT,
            "win" | "windows" | "super" => MOD_WIN,
            other => return Err(format!("unknown modifier {other:?} in {text:?}")),
        };
    }
    if modifiers == 0 {
        return Err(format!("{text:?} needs Ctrl, Alt, Shift or Win"));
    }
    Ok(Hotkey {
        modifiers,
        vk: vk(key).ok_or(format!("unknown key {key:?} in {text:?}"))?,
    })
}

fn vk(key: &str) -> Option<u32> {
    let named = match key {
        "space" => Some(0x20),
        "enter" | "return" => Some(0x0D),
        "tab" => Some(0x09),
        // Esc twice stops Freefall: never a shortcut of its own.
        "esc" | "escape" => None,
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    let bytes = key.as_bytes();
    if bytes.len() == 1 && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return Some(bytes[0].to_ascii_uppercase() as u32);
    }
    let n: u32 = key.strip_prefix('f')?.parse().ok()?;
    (1..=24).contains(&n).then_some(0x70 + n - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_shortcut_is_ctrl_space() {
        assert_eq!(
            parse("Ctrl+Space").unwrap(),
            Hotkey {
                modifiers: MOD_CONTROL,
                vk: 0x20
            }
        );
        assert_eq!(parse(" ctrl + space ").unwrap(), parse("Ctrl+Space").unwrap());
    }

    #[test]
    fn letters_digits_and_function_keys() {
        assert_eq!(parse("Ctrl+Alt+F").unwrap().vk, 'F' as u32);
        assert_eq!(parse("Ctrl+Alt+F").unwrap().modifiers, MOD_CONTROL | MOD_ALT);
        assert_eq!(parse("Win+Shift+7").unwrap().vk, '7' as u32);
        assert_eq!(parse("Ctrl+F1").unwrap().vk, 0x70);
        assert_eq!(parse("Ctrl+F24").unwrap().vk, 0x87);
        assert!(parse("Ctrl+F25").is_err());
    }

    #[test]
    fn a_shortcut_needs_a_modifier_and_a_known_key() {
        assert!(parse("Space").is_err());
        assert!(parse("Hyper+Space").is_err());
        assert!(parse("Ctrl+Banana").is_err());
        assert!(parse("").is_err());
        assert!(parse("Ctrl+Esc").is_err(), "Esc twice is the stop keys");
    }

    #[test]
    fn registered_without_repeat() {
        assert_eq!(
            parse("Ctrl+Space").unwrap().register_flags(),
            MOD_CONTROL | MOD_NOREPEAT
        );
    }
}
