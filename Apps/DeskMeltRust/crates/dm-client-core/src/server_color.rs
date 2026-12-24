//! `DMClient/ServerColor.swift`: a stable palette index for a server, the same on every platform (the colour of a
//! window's border, `DMTheme.serverColors`). FNV-1a, 64 bits, over the UTF-8 bytes of `host:port`.

pub const COUNT: usize = 6;

/// `DMTheme.serverColorComponents`, shared by the server dot and the window's inner border. The first colour is the brand
/// accent.
// parity: P-server-color
pub fn rgb(index: usize, dark: bool) -> (f32, f32, f32) {
    let table = if dark {
        [(0.416, 0.557, 0.812), (0.35, 0.78, 0.58), (0.96, 0.68, 0.32), (0.74, 0.58, 0.94), (0.96, 0.53, 0.63), (0.29, 0.75, 0.88)]
    } else {
        [(0.337, 0.455, 0.725), (0.12, 0.52, 0.38), (0.65, 0.35, 0.08), (0.52, 0.32, 0.72), (0.72, 0.27, 0.38), (0.06, 0.48, 0.60)]
    };
    table[index % COUNT]
}

// parity: P-server-color
pub fn index(host_key: &str) -> usize {
    let mut hash: u64 = 14_695_981_039_346_656_037;
    for byte in host_key.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    (hash % COUNT as u64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `Tests/Fixtures/client/server-color.json` (indices computed apart in Python, the colours of
    /// `DMTheme`), checked by the Swift `ServerColorFixtureTests` too.
    #[test]
    fn matches_the_shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/server-color.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(fixture["count"].as_u64().unwrap() as usize, COUNT);
        for (key, expected) in fixture["index"].as_object().unwrap() {
            assert_eq!(index(key) as u64, expected.as_u64().unwrap(), "{key}");
        }
        for (i, colour) in fixture["colors"].as_array().unwrap().iter().enumerate() {
            for (dark, name) in [(false, "light"), (true, "dark")] {
                let (r, g, b) = rgb(i, dark);
                for (got, want) in [r, g, b].into_iter().zip(colour[name].as_array().unwrap()) {
                    assert!((f64::from(got) - want.as_f64().unwrap()).abs() < 0.001, "{i} {name}: {got} vs {want}");
                }
            }
        }
    }

    #[test]
    fn always_inside_the_palette() {
        for port in 47_800..47_900 {
            assert!(index(&format!("host:{port}")) < COUNT);
        }
    }

    #[test]
    fn known_servers_keep_their_sidebar_and_border_colours_in_both_appearances() {
        let bytes = |(r, g, b): (f32, f32, f32)| [r, g, b].map(|v| (v * 255.0).round() as u8);
        assert_eq!(bytes(rgb(index("win-pc:47800"), false)), [184, 69, 97]);
        assert_eq!(bytes(rgb(index("win-pc:47800"), true)), [245, 135, 161]);
        assert_eq!(bytes(rgb(index("mac-a:47800"), false)), [133, 82, 184]);
        assert_eq!(bytes(rgb(index("mac-a:47800"), true)), [189, 148, 240]);
        assert_eq!(bytes(rgb(0, false)), [86, 116, 185]);
        assert_eq!(bytes(rgb(0, true)), [106, 142, 207]);
        for dark in [false, true] {
            for index in 0..COUNT { assert_eq!(rgb(index, dark), rgb(index + COUNT, dark)); }
        }
    }
}
