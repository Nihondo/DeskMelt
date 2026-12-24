//! `DMTransport/PairingCode.swift`: the shared secret a client presents in `hello`.

/// Crockford base32 without I, L, O and U, so codes survive being read aloud or retyped.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// 16 characters (80 bits) in groups of four, e.g. `7KQ2-M9XD-4R1F-ZB0C`.
pub fn generate() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system random number generator failed");
    from_bytes(bytes)
}

fn from_bytes(bytes: [u8; 16]) -> String {
    let characters: Vec<char> =
        bytes.iter().map(|&byte| ALPHABET[usize::from(byte) % ALPHABET.len()] as char).collect();
    characters.chunks(4).map(|group| group.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

// parity: P-pairing-code
/// Ignores case, spaces and dashes. Compares in constant time.
pub fn matches(candidate: &str, expected: &str) -> bool {
    let (lhs, rhs) = (normalized(candidate), normalized(expected));
    if lhs.len() != rhs.len() || rhs.is_empty() {
        return false;
    }
    lhs.bytes().zip(rhs.bytes()).fold(0u8, |difference, (a, b)| difference | (a ^ b)) == 0
}

pub(crate) fn normalized(code: &str) -> String {
    code.to_uppercase().chars().filter(|&character| character != '-' && !character.is_whitespace()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_grouped_codes_from_alphabet() {
        let code = generate();
        assert_eq!(code.len(), 19);
        assert_eq!(code.split('-').map(str::len).collect::<Vec<_>>(), [4, 4, 4, 4]);
        assert!(code.bytes().all(|byte| byte == b'-' || ALPHABET.contains(&byte)));
        assert_ne!(generate(), code);
        assert_eq!(from_bytes([0, 1, 31, 32, 255, 10, 20, 30, 0, 0, 0, 0, 1, 2, 3, 4]), "01Z0-ZAMY-0000-1234");
    }

    #[test]
    fn matches_ignoring_case_spaces_and_dashes() {
        assert!(matches("7kq2 m9xd-4r1f zb0c", "7KQ2-M9XD-4R1F-ZB0C"));
        assert!(!matches("7KQ2-M9XD-4R1F-ZB0D", "7KQ2-M9XD-4R1F-ZB0C"));
        assert!(!matches("7KQ2-M9XD", "7KQ2-M9XD-4R1F-ZB0C"));
        assert!(!matches("", ""));
    }
}
