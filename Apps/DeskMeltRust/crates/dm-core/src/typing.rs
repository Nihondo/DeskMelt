//! How text is split when it is typed as Unicode key events (`KEYEVENTF_UNICODE`, `InputEvent.text`).
//!
//! W-72: Notepad on Windows 11 (11.2607) mangled text sent in one `SendInput` once it contained a space or a punctuation
//! mark — the first space was followed by a run of one repeated letter, or by nothing (`Chill CCCCCCCC`). Text of letters
//! and digits only was always typed whole. On a Windows 11 PC (2026-11-04, with a throwaway harness) one character per
//! `SendInput` with 30, 40, 60 or 150 ms in between typed everything right; 15 ms, several characters per piece, or
//! waiting only after the space did not.

use std::time::Duration;

/// The time between two pieces. 30 ms was the smallest interval that worked; this leaves some margin.
pub const PACE: Duration = Duration::from_millis(40);

/// The pieces of `text` to send one after another, `PACE` apart: the letters and digits it starts with in one piece,
/// since nothing went wrong before the first space or punctuation mark, then every character on its own (a character
/// outside the BMP stays one piece: it is two UTF-16 units that must go together).
pub fn pieces(text: &str) -> Vec<&str> {
    let split = text.find(|character: char| !character.is_alphanumeric()).unwrap_or(text.len());
    let (head, tail) = text.split_at(split);
    let mut pieces = Vec::new();
    if !head.is_empty() {
        pieces.push(head);
    }
    pieces.extend(tail.char_indices().map(|(index, character)| &tail[index..index + character.len_utf8()]));
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_digits_go_whole() {
        assert_eq!(pieces("abcXYZ123"), ["abcXYZ123"]);
        assert_eq!(pieces("こんにちは世界"), ["こんにちは世界"]);
    }

    #[test]
    fn everything_from_the_first_other_character_goes_one_by_one() {
        assert_eq!(pieces("Chill & Relax"), ["Chill", " ", "&", " ", "R", "e", "l", "a", "x"]);
        assert_eq!(pieces("a.b"), ["a", ".", "b"]);
    }

    #[test]
    fn text_that_starts_with_another_character_has_no_head() {
        assert_eq!(pieces(" x"), [" ", "x"]);
        assert_eq!(pieces("、。"), ["、", "。"]);
    }

    #[test]
    fn a_character_outside_the_bmp_stays_together() {
        assert_eq!(pieces("a 😀b"), ["a", " ", "😀", "b"]);
    }

    #[test]
    fn empty_text_has_no_pieces() {
        assert!(pieces("").is_empty());
    }

    #[test]
    fn the_pieces_put_back_together_are_the_text() {
        let text = "日本語 English 混在 text, ok. 😀";
        assert_eq!(pieces(text).concat(), text);
    }
}
