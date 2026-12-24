use dm_core::keymap::{flags, mac};
use dm_protocol::{InputEvent, ServerPlatform};

/// A parsed keyboard modifier token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    Shift,
    Control,
    Option,
    Command,
    Win,
    Fn,
}

impl Modifier {
    /// Parses a case-insensitive modifier name.
    pub fn parse(token: &str) -> Result<Self, String> {
        match token.trim().to_ascii_lowercase().as_str() {
            "shift" | "⇧" => Ok(Self::Shift),
            "ctrl" | "control" | "ctl" | "⌃" => Ok(Self::Control),
            "alt" | "opt" | "option" | "⌥" => Ok(Self::Option),
            "cmd" | "command" | "⌘" => Ok(Self::Command),
            "win" | "super" | "meta" | "gui" => Ok(Self::Win),
            "fn" | "function" => Ok(Self::Fn),
            other => Err(format!("unknown modifier: {other}")),
        }
    }

    fn flag_bits(self, platform: ServerPlatform) -> (u64, u16) {
        match self {
            Self::Shift => (flags::SHIFT | flags::DEVICE_LEFT_SHIFT, mac::SHIFT),
            Self::Control => (flags::CONTROL | flags::DEVICE_LEFT_CONTROL, mac::CONTROL),
            Self::Option => (flags::OPTION | flags::DEVICE_LEFT_OPTION, mac::OPTION),
            Self::Command => match platform {
                ServerPlatform::Windows => {
                    (flags::CONTROL | flags::DEVICE_LEFT_CONTROL, mac::CONTROL)
                }
                _ => (flags::COMMAND | flags::DEVICE_LEFT_COMMAND, mac::COMMAND),
            },
            Self::Win => match platform {
                ServerPlatform::Windows => {
                    (flags::COMMAND | flags::DEVICE_RIGHT_COMMAND, mac::RIGHT_COMMAND)
                }
                _ => (flags::COMMAND | flags::DEVICE_LEFT_COMMAND, mac::COMMAND),
            },
            Self::Fn => (flags::FUNCTION, mac::FUNCTION),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct KeySpec {
    key_code: u16,
    implicit_shift: bool,
}

/// Converts a list of modifier names (for click/scroll/etc.) into macOS-style modifier flags.
pub fn parse_modifiers(modifiers: &[String], platform: ServerPlatform) -> Result<u64, String> {
    let mut mask = 0u64;
    for item in modifiers {
        let m = Modifier::parse(item)?;
        mask |= m.flag_bits(platform).0;
    }
    Ok(mask)
}

/// Parses a chord like `"cmd+c"`, `"ctrl+shift+p"`, `"enter"`, or `"+"` into DeskMelt `InputEvent`s.
pub fn chord_to_events(chord: &str, platform: ServerPlatform) -> Result<Vec<InputEvent>, String> {
    let trimmed = chord.trim();
    if trimmed.is_empty() {
        return Err("empty key chord".to_string());
    }

    let tokens = split_chord_tokens(trimmed)?;
    let (mod_tokens, key_token) = tokens.split_at(tokens.len() - 1);

    let mut parsed_mods = Vec::with_capacity(mod_tokens.len());
    for token in mod_tokens {
        let m = Modifier::parse(token)?;
        if !parsed_mods.contains(&m) {
            parsed_mods.push(m);
        }
    }

    let key = resolve_key(key_token[0])?;

    let mut flag_steps: Vec<(u16, u64)> = Vec::new();
    let mut combined_flags = 0u64;
    for m in &parsed_mods {
        let (bits, kc) = m.flag_bits(platform);
        if (combined_flags & bits) != bits {
            combined_flags |= bits;
            flag_steps.push((kc, combined_flags));
        }
    }
    if key.implicit_shift && (combined_flags & flags::SHIFT) == 0 {
        let (bits, kc) = Modifier::Shift.flag_bits(platform);
        combined_flags |= bits;
        flag_steps.push((kc, combined_flags));
    }

    let mut events = Vec::with_capacity(flag_steps.len() * 2 + 2);
    for &(kc, mods) in &flag_steps {
        events.push(InputEvent::FlagsChanged {
            key_code: kc,
            modifiers: mods,
        });
    }

    events.push(InputEvent::Key {
        key_code: key.key_code,
        is_down: true,
        is_repeat: false,
        modifiers: combined_flags,
    });
    events.push(InputEvent::Key {
        key_code: key.key_code,
        is_down: false,
        is_repeat: false,
        modifiers: combined_flags,
    });

    // Release modifiers in reverse order.
    let mut remaining = combined_flags;
    for &(kc, _) in flag_steps.iter().rev() {
        let bit_to_clear = match kc {
            k if k == mac::SHIFT => flags::SHIFT | flags::DEVICE_LEFT_SHIFT,
            k if k == mac::CONTROL => flags::CONTROL | flags::DEVICE_LEFT_CONTROL,
            k if k == mac::OPTION => flags::OPTION | flags::DEVICE_LEFT_OPTION,
            k if k == mac::COMMAND => flags::COMMAND | flags::DEVICE_LEFT_COMMAND,
            k if k == mac::RIGHT_COMMAND => flags::COMMAND | flags::DEVICE_RIGHT_COMMAND,
            k if k == mac::FUNCTION => flags::FUNCTION,
            _ => 0,
        };
        remaining &= !bit_to_clear;
        events.push(InputEvent::FlagsChanged {
            key_code: kc,
            modifiers: remaining,
        });
    }

    Ok(events)
}

fn split_chord_tokens(input: &str) -> Result<Vec<&str>, String> {
    if input == "+" {
        return Ok(vec!["+"]);
    }
    if let Some(prefix) = input.strip_suffix("++") {
        let mut parts: Vec<&str> = if prefix.is_empty() {
            Vec::new()
        } else {
            prefix.split('+').map(str::trim).collect()
        };
        if parts.iter().any(|p| p.is_empty()) {
            return Err(format!("invalid key chord: {input}"));
        }
        parts.push("+");
        return Ok(parts);
    }

    let parts: Vec<&str> = input.split('+').map(str::trim).collect();
    if parts.is_empty() || parts.iter().any(|p| p.is_empty()) {
        return Err(format!("invalid key chord: {input}"));
    }
    Ok(parts)
}

fn resolve_key(token: &str) -> Result<KeySpec, String> {
    let trimmed = token.trim();
    if trimmed.chars().count() == 1 {
        let ch = trimmed.chars().next().unwrap();
        if let Some(spec) = single_char_spec(ch) {
            return Ok(spec);
        }
    }

    match trimmed.to_ascii_lowercase().as_str() {
        "return" | "enter" => Ok(plain(0x24)),
        "kp_enter" | "numpad_enter" => Ok(plain(0x4C)),
        "tab" => Ok(plain(0x30)),
        "space" => Ok(plain(0x31)),
        "backspace" | "delete" | "bs" => Ok(plain(0x33)),
        "forward_delete" | "del" | "forwarddelete" => Ok(plain(0x75)),
        "esc" | "escape" => Ok(plain(0x35)),
        "left" | "arrow_left" | "leftarrow" => Ok(plain(0x7B)),
        "right" | "arrow_right" | "rightarrow" => Ok(plain(0x7C)),
        "down" | "arrow_down" | "downarrow" => Ok(plain(0x7D)),
        "up" | "arrow_up" | "uparrow" => Ok(plain(0x7E)),
        "home" => Ok(plain(0x73)),
        "end" => Ok(plain(0x77)),
        "pageup" | "page_up" | "pgup" => Ok(plain(0x74)),
        "pagedown" | "page_down" | "pgdn" => Ok(plain(0x79)),
        "help" | "insert" => Ok(plain(0x72)),
        "eisu" | "eisuu" => Ok(plain(mac::JIS_EISU)),
        "kana" => Ok(plain(mac::JIS_KANA)),
        "plus" => single_char_spec('+').ok_or_else(|| "unreachable".to_string()),
        "minus" => single_char_spec('-').ok_or_else(|| "unreachable".to_string()),
        "comma" => single_char_spec(',').ok_or_else(|| "unreachable".to_string()),
        "period" | "dot" => single_char_spec('.').ok_or_else(|| "unreachable".to_string()),
        "slash" => single_char_spec('/').ok_or_else(|| "unreachable".to_string()),
        "backslash" => single_char_spec('\\').ok_or_else(|| "unreachable".to_string()),
        "semicolon" => single_char_spec(';').ok_or_else(|| "unreachable".to_string()),
        "quote" | "apostrophe" => single_char_spec('\'').ok_or_else(|| "unreachable".to_string()),
        "grave" | "backtick" => single_char_spec('`').ok_or_else(|| "unreachable".to_string()),
        "equal" | "equals" => single_char_spec('=').ok_or_else(|| "unreachable".to_string()),
        "f1" => Ok(plain(0x7A)),
        "f2" => Ok(plain(0x78)),
        "f3" => Ok(plain(0x63)),
        "f4" => Ok(plain(0x76)),
        "f5" => Ok(plain(0x60)),
        "f6" => Ok(plain(0x61)),
        "f7" => Ok(plain(0x62)),
        "f8" => Ok(plain(0x64)),
        "f9" => Ok(plain(0x65)),
        "f10" => Ok(plain(0x6D)),
        "f11" => Ok(plain(0x67)),
        "f12" => Ok(plain(0x6F)),
        "f13" => Ok(plain(0x69)),
        "f14" => Ok(plain(0x6B)),
        "f15" => Ok(plain(0x71)),
        "f16" => Ok(plain(0x6A)),
        "f17" => Ok(plain(0x40)),
        "f18" => Ok(plain(0x4F)),
        "f19" => Ok(plain(0x50)),
        "f20" => Ok(plain(0x5A)),
        other => Err(format!("unsupported key: {other}")),
    }
}

const fn plain(key_code: u16) -> KeySpec {
    KeySpec {
        key_code,
        implicit_shift: false,
    }
}

/// A character's key on a US keyboard and whether it needs Shift: the clients' table
/// (`dm_client_core::gamepad_keys::ansi_key`, Swift `ANSIKeyCharacters`; G-83 X1, 2026-12-07: this file had a copy).
fn single_char_spec(ch: char) -> Option<KeySpec> {
    dm_client_core::gamepad_keys::ansi_key(ch).map(|(key_code, implicit_shift)| KeySpec { key_code, implicit_shift })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_core::keymap::{CommandKeyMapping, KeyStroke, KeyTranslator, win_key};

    #[test]
    fn every_printable_ascii_character_has_a_key() {
        // The copy this file had (G-83 X1) covered all of printable ASCII; the shared table must too.
        for ch in (0x20u8..0x7F).map(char::from) {
            assert!(single_char_spec(ch).is_some(), "{ch:?}");
        }
        let spec = |ch| single_char_spec(ch).map(|s| (s.key_code, s.implicit_shift));
        assert_eq!(spec('A'), Some((0x00, true)));
        assert_eq!(spec('~'), Some((0x32, true)));
        assert_eq!(spec(' '), Some((0x31, false)));
        assert_eq!(spec('é'), None);
    }

    #[test]
    fn mac_cmd_c_sequence_and_flags() {
        let events = chord_to_events("cmd+c", ServerPlatform::MacOs).unwrap();
        assert_eq!(events.len(), 4);
        assert!(matches!(
            events[0],
            InputEvent::FlagsChanged { key_code, modifiers }
            if key_code == mac::COMMAND && (modifiers & flags::COMMAND) != 0
        ));
        assert!(matches!(
            events[1],
            InputEvent::Key { key_code: 0x08, is_down: true, modifiers, .. }
            if (modifiers & flags::COMMAND) != 0
        ));
        assert!(matches!(
            events[2],
            InputEvent::Key { key_code: 0x08, is_down: false, .. }
        ));
        assert!(matches!(
            events[3],
            InputEvent::FlagsChanged { key_code, modifiers: 0 } if key_code == mac::COMMAND
        ));
    }

    #[test]
    fn windows_ctrl_shift_p_and_win_r_roundtrip() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Split);

        let events = chord_to_events("ctrl+shift+p", ServerPlatform::Windows).unwrap();
        let mut strokes = Vec::new();
        for ev in events {
            match ev {
                InputEvent::Key { key_code, is_down, modifiers, .. } => {
                    strokes.extend(translator.key(key_code, is_down, modifiers));
                }
                InputEvent::FlagsChanged { key_code, modifiers } => {
                    strokes.extend(translator.flags_changed(key_code, modifiers));
                }
                _ => {}
            }
        }
        let w_ctrl = win_key(mac::CONTROL, CommandKeyMapping::Split).unwrap();
        let w_shift = win_key(mac::SHIFT, CommandKeyMapping::Split).unwrap();
        let w_p = win_key(0x23, CommandKeyMapping::Split).unwrap();
        assert!(strokes.contains(&KeyStroke { key: w_ctrl, is_down: true }));
        assert!(strokes.contains(&KeyStroke { key: w_shift, is_down: true }));
        assert!(strokes.contains(&KeyStroke { key: w_p, is_down: true }));
        assert!(strokes.contains(&KeyStroke { key: w_p, is_down: false }));
        assert!(strokes.contains(&KeyStroke { key: w_ctrl, is_down: false }));
        assert!(!translator.is_holding_keys());

        let win_events = chord_to_events("win+r", ServerPlatform::Windows).unwrap();
        let mut win_strokes = Vec::new();
        for ev in win_events {
            match ev {
                InputEvent::Key { key_code, is_down, modifiers, .. } => {
                    win_strokes.extend(translator.key(key_code, is_down, modifiers));
                }
                InputEvent::FlagsChanged { key_code, modifiers } => {
                    win_strokes.extend(translator.flags_changed(key_code, modifiers));
                }
                _ => {}
            }
        }
        let w_rwin = win_key(mac::RIGHT_COMMAND, CommandKeyMapping::Split).unwrap();
        let w_r = win_key(0x0F, CommandKeyMapping::Split).unwrap();
        assert!(win_strokes.contains(&KeyStroke { key: w_rwin, is_down: true }));
        assert!(win_strokes.contains(&KeyStroke { key: w_r, is_down: true }));
        assert!(!translator.is_holding_keys());
    }

    #[test]
    fn plus_chord_and_errors() {
        let ev = chord_to_events("cmd++", ServerPlatform::MacOs).unwrap();
        assert!(ev.iter().any(|e| matches!(e, InputEvent::Key { key_code: 0x18, is_down: true, modifiers, .. } if (modifiers & (flags::COMMAND | flags::SHIFT)) == (flags::COMMAND | flags::SHIFT))));

        let solo = chord_to_events("+", ServerPlatform::MacOs).unwrap();
        assert!(solo.iter().any(|e| matches!(e, InputEvent::Key { key_code: 0x18, is_down: true, modifiers, .. } if (modifiers & flags::SHIFT) != 0)));

        assert!(chord_to_events("", ServerPlatform::MacOs).is_err());
        assert!(chord_to_events("bogus+a", ServerPlatform::MacOs).is_err());
    }
}
