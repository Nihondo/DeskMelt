//! What a server accepts from a client's `openStream` and `requestThumbnail` (`EncodingPolicy` in DMProtocol does the
//! same for the Mac server). Both pass the cases of `Packages/DeskMeltKit/Tests/Fixtures/server/encoding-policy.json`.

/// The highest frame rate a stream ever runs at.
pub const MAX_FRAME_RATE: i64 = 120;
/// The range of a thumbnail's largest side, in pixels.
pub const THUMBNAIL_PIXEL_SIZE: (i64, i64) = (16, 2048);

// parity: P-encoding-policy
/// The frame rate a stream runs at: what the client asked for, never above the server's setting, within 1...120.
pub fn frame_rate(requested: Option<i64>, server_maximum: i64) -> i64 {
    requested.map_or(server_maximum, |rate| rate.min(server_maximum)).clamp(1, MAX_FRAME_RATE)
}

/// The largest side of a thumbnail a client asked for, within 16...2048 pixels.
pub fn thumbnail_pixel_size(requested: i64) -> i64 {
    requested.clamp(THUMBNAIL_PIXEL_SIZE.0, THUMBNAIL_PIXEL_SIZE.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/encoding-policy.json");
        let fixture: Value = serde_json::from_str(text).unwrap();
        for case in fixture["frameRate"].as_array().unwrap() {
            let rate = frame_rate(case["requested"].as_i64(), case["serverMaximum"].as_i64().unwrap());
            assert_eq!(rate, case["expected"].as_i64().unwrap(), "{}", case["name"]);
        }
        for case in fixture["thumbnailPixelSize"].as_array().unwrap() {
            let size = thumbnail_pixel_size(case["requested"].as_i64().unwrap());
            assert_eq!(size, case["expected"].as_i64().unwrap(), "{}", case["name"]);
        }
    }
}
