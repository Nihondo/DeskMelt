//! Codec selection, bit rate targets and timestamp ownership, independent of Media Foundation.

use std::collections::VecDeque;

use dm_protocol::VideoCodec;
use serde::{Deserialize, Serialize};

/// Saved preference. Existing `h264` and `hevc` settings retain their meaning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CodecChoice {
    #[default]
    Automatic,
    Hevc,
    H264,
}

impl CodecChoice {
    pub const ALL: [Self; 3] = [Self::Automatic, Self::Hevc, Self::H264];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|value| *value == self).expect("listed in ALL")
    }

    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_default()
    }

    pub fn preferred(self, capabilities: &Capabilities) -> VideoCodec {
        match self {
            Self::H264 => VideoCodec::H264,
            Self::Hevc => VideoCodec::Hevc,
            Self::Automatic if capabilities.supports(VideoCodec::Hevc) => VideoCodec::Hevc,
            Self::Automatic => VideoCodec::H264,
        }
    }

    /// A client's explicit codec takes precedence. Only an automatic, unrequested HEVC start may fall back.
    pub fn select(self, request: Option<VideoCodec>, capabilities: &Capabilities) -> Result<Selection, String> {
        let codec = request.unwrap_or_else(|| self.preferred(capabilities));
        if let Some(reason) = capabilities.unavailable(codec) {
            return Err(format!("{codec:?}: {reason}"));
        }
        Ok(Selection {
            codec,
            fallback: (request.is_none()
                && self == Self::Automatic
                && codec == VideoCodec::Hevc
                && capabilities.supports(VideoCodec::H264))
            .then_some(VideoCodec::H264),
        })
    }
}

/// Startup encoder probes only; decoder extensions never determine these values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub gpu_name: Option<String>,
    pub h264_encoder: Option<String>,
    pub hevc_encoder: Option<String>,
    pub h264_unavailable: Option<String>,
    pub hevc_unavailable: Option<String>,
    /// An encoder that works returned nothing for a frame whose width and height are not multiples of 4 (the Intel
    /// Quick Sync H.264 MFT of an HD Graphics 520 with its 2021 driver: the stream ended after 3 s). Every encoder then
    /// takes a picture padded to multiples of 4, and its SPS crops the padding off (`size_step`, `dm_core::sps_crop`).
    pub needs_size_multiple_of_four: bool,
}

impl Capabilities {
    /// The multiple an encoder's coded width and height are padded to: 2 (NV12), or 4 when an encoder needs it.
    pub fn size_step(&self) -> u32 {
        if self.needs_size_multiple_of_four { 4 } else { 2 }
    }

    pub fn encoder_name(&self, codec: VideoCodec) -> Option<&str> {
        match codec {
            VideoCodec::H264 => self.h264_encoder.as_deref(),
            VideoCodec::Hevc => self.hevc_encoder.as_deref(),
        }
    }
    pub fn unavailable(&self, codec: VideoCodec) -> Option<&str> {
        match codec {
            VideoCodec::H264 => self.h264_unavailable.as_deref(),
            VideoCodec::Hevc => self.hevc_unavailable.as_deref(),
        }
    }

    pub fn supports(&self, codec: VideoCodec) -> bool {
        self.unavailable(codec).is_none()
    }

    pub fn supported_codecs(&self) -> Vec<VideoCodec> {
        [VideoCodec::H264, VideoCodec::Hevc].into_iter().filter(|codec| self.supports(*codec)).collect()
    }
}

/// `size` rounded up to multiples of `step` (a power of two): the picture an encoder is given for a picture of `size`.
pub fn padded_size((width, height): (u32, u32), step: u32) -> (u32, u32) {
    let round = |pixels: u32| pixels.max(1).next_multiple_of(step);
    (round(width), round(height))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub codec: VideoCodec,
    pub fallback: Option<VideoCodec>,
}

impl Selection {
    /// Prepare before publishing a stream. There is at most one fallback, and the returned codec is the actual one.
    pub fn prepare<T, E>(
        self,
        mut create: impl FnMut(VideoCodec) -> Result<T, E>,
    ) -> Result<(VideoCodec, T), Vec<(VideoCodec, E)>> {
        match create(self.codec) {
            Ok(value) => Ok((self.codec, value)),
            Err(first) => match self.fallback {
                Some(codec) => {
                    create(codec).map(|value| (codec, value)).map_err(|last| vec![(self.codec, first), (codec, last)])
                }
                None => Err(vec![(self.codec, first)]),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimestampError {
    Unknown,
    Reordered,
}

/// Only the latest requested bit rate may trigger recreation, including callbacks queued before a target change.
pub struct BitRateTarget {
    rate: u32,
    recreate: bool,
}

impl BitRateTarget {
    pub fn new(rate: u32) -> Self {
        Self { rate, recreate: false }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// A changed target supersedes both a pending recreation and any late response to the previous target.
    pub fn request(&mut self, rate: u32) {
        if rate != self.rate {
            self.rate = rate;
            self.recreate = false;
        }
    }

    pub fn require_recreation(&mut self, rate: u32) {
        if rate == self.rate {
            self.recreate = true;
        }
    }

    pub fn needs_recreation(&self) -> bool {
        self.recreate
    }

    pub fn take_recreation(&mut self) -> Option<u32> {
        std::mem::take(&mut self.recreate).then_some(self.rate)
    }
}

/// The texture slot a recreated encoder starts from: the newest picture of the stream. That is the captured one not yet
/// handed to the encoder, else the last one handed to it (the old encoder's outputs are ignored from now on, and one that
/// stopped after a bit rate change returns none: W-116), else the last one sent.
pub fn slot_after_recreation(latest: Option<usize>, newest_encoding: Option<usize>, last_sent: Option<usize>) -> Option<usize> {
    latest.or(newest_encoding).or(last_sent)
}

/// The bit rate a refine encodes the still picture again at (W-73): four times the current one up to `ceiling`, unless a
/// change of the bit rate recreates this codec's encoder (W-116: Intel's HEVC MFT on HD Graphics 520). There every rise,
/// return and cancelled refine recreated the encoder and sent a key frame, and the return's key frame at the old rate
/// replaced the refined picture at once (W-120: seven key frames in six seconds for a blinking caret). Such a refine
/// encodes the picture again at the current rate, which changes nothing in the encoder.
pub fn refine_bit_rate(current: i64, ceiling: i64, recreates_for_bit_rate: bool) -> i64 {
    if recreates_for_bit_rate { current } else { (current * 4).min(ceiling) }
}

/// Whether a running encoder has shown that it took a bit rate set on it (W-116): only the output of a frame fed after the
/// change counts. Frames already in the encoder when the rate changed can come out first, and an error after them still
/// means the encoder could not take the new rate (Intel's HEVC MFT on HD Graphics 520 refuses the next input).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveBitRateCheck {
    /// None: nothing to prove. `Some(None)`: changed, no frame fed since. `Some(Some(t))`: the first frame fed since has
    /// sample time `t`.
    state: Option<Option<i64>>,
}

impl LiveBitRateCheck {
    /// A bit rate was set on the running encoder.
    pub fn changed(&mut self) {
        self.state = Some(None);
    }

    /// A frame with `sample_time` went into the encoder.
    pub fn fed(&mut self, sample_time: i64) {
        if self.state == Some(None) {
            self.state = Some(Some(sample_time));
        }
    }

    /// The encoder returned the frame of `sample_time` (sample times only grow).
    pub fn returned(&mut self, sample_time: i64) {
        if let Some(Some(first)) = self.state
            && sample_time >= first
        {
            self.state = None;
        }
    }

    /// An error now means the encoder could not take the bit rate set on it.
    pub fn is_untested(&self) -> bool {
        self.state.is_some()
    }
}

/// Metadata remains attached to the submitted PTS, including when the MFT discards inputs internally.
pub struct PendingFrames<T> {
    frames: VecDeque<(i64, T)>,
    last_input: i64,
    last_output: Option<i64>,
}

impl<T> Default for PendingFrames<T> {
    fn default() -> Self {
        Self { frames: VecDeque::new(), last_input: -1, last_output: None }
    }
}

impl<T> PendingFrames<T> {
    pub fn front(&self) -> Option<&T> {
        self.frames.front().map(|(_, value)| value)
    }

    /// Distinguish captures in the same 100ns tick, and a capture queued after a newer refine timestamp.
    /// The original capture time stays in the caller's metadata.
    pub fn push(&mut self, suggested_time: i64, value: T) -> i64 {
        let time = suggested_time.max(self.last_input.saturating_add(1));
        self.last_input = time;
        self.frames.push_back((time, value));
        time
    }

    /// Older pending inputs are discarded only on a known, increasing output PTS. A later reordered output fails.
    pub fn take(&mut self, time: i64) -> Result<(T, Vec<T>), TimestampError> {
        if self.last_output.is_some_and(|last| time <= last) {
            return Err(TimestampError::Reordered);
        }
        let index = self.frames.iter().position(|(pts, _)| *pts == time).ok_or(TimestampError::Unknown)?;
        let dropped = self.frames.drain(..index).map(|(_, value)| value).collect();
        let (_, value) = self.frames.pop_front().expect("matched above");
        self.last_output = Some(time);
        Ok((value, dropped))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refine_raises_the_bit_rate_only_where_that_does_not_recreate_the_encoder() {
        assert_eq!(refine_bit_rate(4_000_000, 40_000_000, false), 16_000_000);
        assert_eq!(refine_bit_rate(12_000_000, 40_000_000, false), 40_000_000, "up to the ceiling");
        // W-120: HD Graphics 520's HEVC recreates the encoder for a new bit rate: the refine keeps the rate.
        assert_eq!(refine_bit_rate(4_000_000, 40_000_000, true), 4_000_000);
    }

    #[test]
    fn a_recreated_encoder_starts_from_the_newest_picture() {
        // A was sent, B is in the encoder: B, not A (W-116 review).
        assert_eq!(slot_after_recreation(None, Some(1), Some(0)), Some(1));
        // C waits besides: C.
        assert_eq!(slot_after_recreation(Some(2), Some(1), Some(0)), Some(2));
        assert_eq!(slot_after_recreation(None, None, Some(0)), Some(0));
        assert_eq!(slot_after_recreation(None, None, None), None);
    }

    #[test]
    fn only_a_frame_fed_after_a_bit_rate_change_proves_the_encoder_took_it() {
        let mut check = LiveBitRateCheck::default();
        assert!(!check.is_untested());
        // Frames 10 and 11 were in the encoder when the rate changed: their outputs prove nothing (W-116 review).
        check.changed();
        check.returned(10);
        assert!(check.is_untested());
        check.fed(12);
        check.returned(11);
        assert!(check.is_untested());
        check.fed(13);
        check.returned(12);
        assert!(!check.is_untested());
        // A second change before the first frame after it came out starts again from the next frame fed.
        check.changed();
        check.fed(14);
        check.changed();
        check.returned(14);
        assert!(check.is_untested());
        check.fed(15);
        check.returned(15);
        assert!(!check.is_untested());
        // Outputs with nothing to prove change nothing.
        check.returned(16);
        assert!(!check.is_untested());
    }

    #[test]
    fn cancelled_refine_cannot_recreate_at_the_old_rate() {
        let mut target = BitRateTarget::new(4_000_000);
        target.request(16_000_000);
        target.require_recreation(16_000_000);
        assert!(target.needs_recreation());
        target.request(4_000_000); // Motion, discard or refine completion restores the ordinary rate.
        assert_eq!(target.take_recreation(), None);
        target.require_recreation(16_000_000); // A callback may also arrive after the cancellation.
        assert_eq!(target.take_recreation(), None);
        assert_eq!(target.rate(), 4_000_000);
    }

    #[test]
    fn rate_controller_update_supersedes_pending_and_late_responses() {
        let mut target = BitRateTarget::new(4_000_000);
        target.require_recreation(4_000_000);
        target.request(3_500_123);
        target.require_recreation(4_000_000);
        assert_eq!(target.take_recreation(), None);
        target.require_recreation(3_500_123);
        assert_eq!(target.take_recreation(), Some(3_500_123));
        assert_eq!(target.take_recreation(), None);
    }

    #[test]
    fn target_changes_during_recreation_remain_available_for_the_new_encoder() {
        let mut target = BitRateTarget::new(16_000_000);
        target.require_recreation(16_000_000);
        let creating = target.take_recreation().unwrap();
        target.request(4_000_000);
        target.request(3_000_000);
        assert_ne!(target.rate(), creating);
        assert_eq!(target.rate(), 3_000_000);
        target.require_recreation(3_000_000);
        assert_eq!(target.take_recreation(), Some(3_000_000));
    }

    #[test]
    fn repeated_target_does_not_cancel_a_required_recreation() {
        let mut target = BitRateTarget::new(4_000_000);
        target.require_recreation(4_000_000);
        target.request(4_000_000);
        assert_eq!(target.take_recreation(), Some(4_000_000));
    }

    fn caps(h264: bool, hevc: bool) -> Capabilities {
        Capabilities {
            gpu_name: None,
            h264_encoder: h264.then(|| "Test H.264".into()),
            hevc_encoder: hevc.then(|| "Test HEVC".into()),
            h264_unavailable: (!h264).then(|| "H264 probe failed".into()),
            hevc_unavailable: (!hevc).then(|| "HEVC probe failed".into()),
            needs_size_multiple_of_four: false,
        }
    }

    #[test]
    fn sizes_are_padded_to_the_step_an_encoder_needs() {
        let mut capabilities = caps(true, true);
        assert_eq!(capabilities.size_step(), 2);
        assert_eq!(padded_size((978, 510), capabilities.size_step()), (978, 510));
        capabilities.needs_size_multiple_of_four = true;
        assert_eq!(capabilities.size_step(), 4);
        // The sizes that failed on x270, and one that worked there.
        assert_eq!(padded_size((978, 510), 4), (980, 512));
        assert_eq!(padded_size((1140, 586), 4), (1140, 588));
        assert_eq!(padded_size((1004, 580), 4), (1004, 580));
        assert_eq!(padded_size((2, 2), 4), (4, 4));
    }

    #[test]
    fn requests_preferences_and_capabilities_form_one_selection_table() {
        for h264 in [false, true] {
            for hevc in [false, true] {
                let capabilities = caps(h264, hevc);
                for choice in CodecChoice::ALL {
                    for request in [None, Some(VideoCodec::H264), Some(VideoCodec::Hevc)] {
                        let expected = request.unwrap_or(match choice {
                            CodecChoice::Hevc => VideoCodec::Hevc,
                            CodecChoice::Automatic if hevc => VideoCodec::Hevc,
                            _ => VideoCodec::H264,
                        });
                        let selected = choice.select(request, &capabilities);
                        assert_eq!(selected.is_ok(), capabilities.supports(expected));
                        if let Ok(selected) = selected {
                            assert_eq!(selected.codec, expected);
                            assert_eq!(
                                selected.fallback.is_some(),
                                choice == CodecChoice::Automatic && request.is_none() && hevc && h264
                            );
                        } else {
                            assert!(selected.unwrap_err().contains("probe failed"));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn only_automatic_start_retries_and_reports_the_actual_codec() {
        let mut attempts = Vec::new();
        let automatic = CodecChoice::Automatic.select(None, &caps(true, true)).unwrap();
        let actual = automatic
            .prepare(|codec| {
                attempts.push(codec);
                if codec == VideoCodec::Hevc { Err("size unavailable") } else { Ok(42) }
            })
            .unwrap();
        assert_eq!(actual, (VideoCodec::H264, 42));
        assert_eq!(attempts, [VideoCodec::Hevc, VideoCodec::H264]);
        let failures = automatic.prepare::<(), _>(|_| Err("initialization failed")).unwrap_err();
        assert_eq!(failures.len(), 2);
        let forced = CodecChoice::Hevc.select(None, &caps(true, true)).unwrap();
        assert_eq!(
            forced.prepare::<(), _>(|_| Err("initialization failed")).unwrap_err(),
            [(VideoCodec::Hevc, "initialization failed")]
        );
        // An actual parent codec is an explicit request for children, even if the global preference later changes.
        assert_eq!(
            CodecChoice::Automatic.select(Some(actual.0), &caps(true, true)).unwrap(),
            Selection { codec: VideoCodec::H264, fallback: None }
        );
    }

    #[test]
    fn output_pts_retains_capture_and_slot_and_releases_dropped_prefix() {
        let mut pending = PendingFrames::default();
        pending.push(100, (10_u64, 0));
        pending.push(200, (20, 1));
        pending.push(300, (30, 2));
        assert_eq!(pending.take(999), Err(TimestampError::Unknown));
        assert_eq!(pending.take(200), Ok(((20, 1), vec![(10, 0)])));
        assert_eq!(pending.take(100), Err(TimestampError::Reordered));
        assert_eq!(pending.take(300), Ok(((30, 2), vec![])));
        assert_eq!(pending.take(300), Err(TimestampError::Reordered));
    }

    #[test]
    fn quantized_and_refine_timestamps_do_not_alias_original_metadata() {
        let mut pending = PendingFrames::default();
        let first = pending.push(100, (10_099, 2));
        let refine = pending.push(100, (10_098, 1));
        let capture = pending.push(99, (9_900, 0));
        assert_eq!([first, refine, capture], [100, 101, 102]);
        assert_eq!(pending.take(refine), Ok(((10_098, 1), vec![(10_099, 2)])));
        assert_eq!(pending.take(capture), Ok(((9_900, 0), vec![])));
    }
}
