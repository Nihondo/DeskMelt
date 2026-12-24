//! The text an input method is composing, as the Windows IME (IMM32) reports it: the string, the caret in it and which
//! clause is the one being converted. The window draws it in a small box at the remote caret (the Mac client's
//! `MarkedTextView`) and sends only what is committed as `InputEvent.text`.
//!
//! All positions are UTF-16 code units, as IMM32 reports them and DirectWrite takes them.

/// `ATTR_TARGET_CONVERTED` and `ATTR_TARGET_NOTCONVERTED` of `imm.h`: the clause the user is working on.
const ATTR_TARGET_CONVERTED: u8 = 1;
const ATTR_TARGET_NOTCONVERTED: u8 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Composition {
    pub text: String,
    /// The caret inside `text`.
    pub cursor: usize,
    /// The first clause that is being converted (start and end), if the input method marks one.
    pub target: Option<(usize, usize)>,
    /// The length of `text` in UTF-16 code units.
    pub length: usize,
}

impl Composition {
    /// `units` is `GCS_COMPSTR`, `cursor` `GCS_CURSORPOS` and `attributes` `GCS_COMPATTR` (one byte per unit, possibly
    /// missing). Nothing to compose (an empty string) gives `None`.
    pub fn from_ime(units: &[u16], cursor: usize, attributes: &[u8]) -> Option<Self> {
        if units.is_empty() {
            return None;
        }
        let is_target = |attribute: &u8| matches!(*attribute, ATTR_TARGET_CONVERTED | ATTR_TARGET_NOTCONVERTED);
        let target = attributes.iter().position(is_target).map(|start| {
            let length = attributes[start..].iter().take_while(|attribute| is_target(attribute)).count();
            (start, (start + length).min(units.len()))
        });
        Some(Self {
            text: String::from_utf16_lossy(units),
            cursor: cursor.min(units.len()),
            target: target.filter(|(start, end)| start < end),
            length: units.len(),
        })
    }
}

/// Assembles the characters of `WM_CHAR`, which delivers a character outside the BMP as two messages (the high surrogate
/// first).
#[derive(Clone, Copy, Debug, Default)]
pub struct CharAssembler {
    high_surrogate: Option<u16>,
}

impl CharAssembler {
    /// The text one `WM_CHAR` adds: nothing for control characters (Return, Tab and Backspace go to the remote window as
    /// keys) and for the first half of a surrogate pair.
    pub fn push(&mut self, unit: u16) -> Option<String> {
        match unit {
            0xD800..=0xDBFF => {
                self.high_surrogate = Some(unit);
                None
            }
            0xDC00..=0xDFFF => {
                let high = self.high_surrogate.take()?;
                Some(String::from_utf16_lossy(&[high, unit]))
            }
            _ => {
                self.high_surrogate = None;
                if unit < 0x20 || unit == 0x7F {
                    return None;
                }
                Some(String::from_utf16_lossy(&[unit]))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn nothing_composed_is_none() {
        assert_eq!(Composition::from_ime(&[], 0, &[]), None);
    }

    #[test]
    fn the_converted_clause_is_the_first_run_of_target_attributes() {
        // 「きょうは」: the first clause (2 units) is converted, the rest is input.
        let composition = Composition::from_ime(&units("今日は"), 2, &[1, 1, 0]).expect("composition");
        assert_eq!(composition.text, "今日は");
        assert_eq!(composition.target, Some((0, 2)));
        assert_eq!(composition.cursor, 2);
        assert_eq!(composition.length, 3);
        // A later clause with the not-converted target attribute.
        let composition = Composition::from_ime(&units("あいう"), 3, &[0, 3, 3]).expect("composition");
        assert_eq!(composition.target, Some((1, 3)));
    }

    #[test]
    fn plain_input_has_no_target_and_missing_attributes_are_fine() {
        assert_eq!(Composition::from_ime(&units("kyo"), 3, &[0, 0, 0]).expect("composition").target, None);
        assert_eq!(Composition::from_ime(&units("kyo"), 3, &[]).expect("composition").target, None);
    }

    #[test]
    fn the_caret_and_the_clause_stay_inside_the_text() {
        let composition = Composition::from_ime(&units("ab"), 9, &[1, 1, 1, 1]).expect("composition");
        assert_eq!(composition.cursor, 2);
        assert_eq!(composition.target, Some((0, 2)));
    }

    #[test]
    fn characters_come_one_message_at_a_time() {
        let mut assembler = CharAssembler::default();
        assert_eq!(assembler.push('a' as u16), Some("a".into()));
        assert_eq!(assembler.push(0x20), Some(" ".into()));
        for control in [0x0D, 0x08, 0x09, 0x1B, 0x7F, 0x01] {
            assert_eq!(assembler.push(control), None);
        }
        // 𠮷 (U+20BB7) arrives as a pair.
        assert_eq!(assembler.push(0xD842), None);
        assert_eq!(assembler.push(0xDFB7), Some("𠮷".into()));
        // A lone low surrogate and an interrupted pair give nothing.
        assert_eq!(assembler.push(0xDFB7), None);
        assert_eq!(assembler.push(0xD842), None);
        assert_eq!(assembler.push('b' as u16), Some("b".into()));
        assert_eq!(assembler.push(0xDFB7), None);
    }
}
