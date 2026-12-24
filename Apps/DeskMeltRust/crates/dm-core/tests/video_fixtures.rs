//! What Windows servers' encoders really send (TEST-EXPANSION Phase 1b): `Packages/DeskMeltKit/Tests/Fixtures/video-windows`
//! holds the first frames of streams as they came over the wire (`u32 length | VideoPacket payload`), recorded by
//! `scripts/live/record_video_fixture.py`; `cases.json` gives each one's codec and picture size. The Swift
//! `WindowsEncoderFixtureTests` decode them; here every frame is read as the clients read it and every key frame's SPS must
//! show that size once its cropping is applied (`sps_crop::picture_size`; W-115's padded H.264 is among them). Their
//! SPSs say limited range but no colours, and `sps_color` makes them say BT.709 (W-20).

use std::path::PathBuf;

use dm_core::sps_color::{BT709, VideoSignal, declared_bt709, video_signal};
use dm_core::sps_crop::picture_size;
use dm_protocol::{Kind, VideoCodec, WireMessage, decode};
use serde_json::Value;

fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../Packages/DeskMeltKit/Tests/Fixtures/video-windows")
}

fn payloads(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let length = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        out.push(&rest[4..4 + length]);
        rest = &rest[4 + length..];
    }
    out
}

#[test]
fn every_key_frame_shows_the_windows_size() {
    let cases: Value = serde_json::from_str(&std::fs::read_to_string(directory().join("cases.json")).unwrap()).unwrap();
    let cases = cases["cases"].as_array().unwrap();
    assert!(cases.len() >= 4);
    for case in cases {
        let file = case["file"].as_str().unwrap();
        let codec = if case["codec"] == "hevc" { VideoCodec::Hevc } else { VideoCodec::H264 };
        let size = (case["width"].as_u64().unwrap() as u32, case["height"].as_u64().unwrap() as u32);
        let data = std::fs::read(directory().join(file)).unwrap();
        let frames = payloads(&data);
        assert_eq!(frames.len() as u64, case["frames"].as_u64().unwrap(), "{file}");
        let mut keys = 0;
        for (index, payload) in frames.iter().enumerate() {
            let WireMessage::Video(packet) = decode(Kind::Video, payload).unwrap() else { panic!("{file} #{index}: not video") };
            assert_eq!(packet.codec, codec, "{file} #{index}");
            assert!(index > 0 || packet.is_key_frame, "{file}: the first frame is a key frame");
            if !packet.is_key_frame {
                assert!(packet.parameter_sets.is_empty(), "{file} #{index}: a delta frame carries no parameter sets");
                continue;
            }
            keys += 1;
            let shown: Vec<_> = packet.parameter_sets.iter().filter_map(|set| picture_size(codec, set)).collect();
            assert_eq!(shown, vec![size], "{file} #{index}: the SPS's picture size");
        }
        assert!(keys >= 1, "{file}");
    }
}

#[test]
fn a_size_off_the_multiple_of_four_is_among_them() {
    let cases: Value = serde_json::from_str(&std::fs::read_to_string(directory().join("cases.json")).unwrap()).unwrap();
    let off = |case: &Value| case["codec"] == "h264" && (!case["width"].as_u64().unwrap().is_multiple_of(4) || !case["height"].as_u64().unwrap().is_multiple_of(4));
    assert!(cases["cases"].as_array().unwrap().iter().any(off), "an H.264 picture W-115 pads and crops");
}

#[test]
fn every_sps_says_only_the_range_and_can_declare_bt709() {
    let cases: Value = serde_json::from_str(&std::fs::read_to_string(directory().join("cases.json")).unwrap()).unwrap();
    for case in cases["cases"].as_array().unwrap() {
        let file = case["file"].as_str().unwrap();
        let codec = if case["codec"] == "hevc" { VideoCodec::Hevc } else { VideoCodec::H264 };
        let size = (case["width"].as_u64().unwrap() as u32, case["height"].as_u64().unwrap() as u32);
        let data = std::fs::read(directory().join(file)).unwrap();
        for payload in payloads(&data) {
            let WireMessage::Video(packet) = decode(Kind::Video, payload).unwrap() else { panic!("{file}: not video") };
            for set in packet.parameter_sets.iter().filter(|set| picture_size(codec, set).is_some()) {
                // Recorded before W-20: what the Windows PCs' encoders write themselves.
                assert_eq!(video_signal(codec, set), Some(VideoSignal { full_range: Some(false), colour: None }), "{file}");
                let declared = declared_bt709(codec, set).unwrap_or_else(|| panic!("{file}: cannot declare"));
                assert_eq!(video_signal(codec, &declared), Some(VideoSignal { full_range: Some(false), colour: Some(BT709) }));
                assert_eq!(picture_size(codec, &declared), Some(size), "{file}");
            }
        }
    }
}
