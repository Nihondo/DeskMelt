//! `DMClient/HostAudioPlayer.swift` without the audio engine: one server's sound as it arrives (Opus or PCM16 packets
//! every 10–20 ms), decoded into a queue of interleaved stereo samples at 48 kHz. `AudioJitterPolicy` decides, for each
//! packet, whether it is queued or dropped and when playing starts; the device's render callback calls `mix_into` to
//! take what it needs and says so when the queue runs dry (an underrun).
//!
//! The device side (WASAPI in `deskmelt-client-win`) only has to call `push` from the connection's thread and `mix_into`
//! from its own, both under one lock.

use std::collections::VecDeque;

use dm_protocol::{AudioCodecKind, AudioFormat, AudioPacket};
use unsafe_libopus::{OpusDecoder, opus_decode_float, opus_decoder_create, opus_decoder_destroy};

use crate::jitter::{AudioJitterPolicy, Decision};
use crate::overlay::AudioStats;

pub const SAMPLE_RATE: u32 = 48_000;
/// What the device is given: interleaved stereo.
pub const CHANNELS: usize = 2;
/// The longest Opus frame (120 ms).
const MAX_FRAMES: usize = 5760;
/// A queue this long means the device stopped taking sound: it is cleared rather than played late.
const MAX_QUEUED_SECONDS: f64 = 1.0;
const STATS_INTERVAL_NS: u64 = 1_000_000_000;

struct Decoder(*mut OpusDecoder);

// The decoder is used from one thread at a time (the source is behind a lock).
unsafe impl Send for Decoder {}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { opus_decoder_destroy(self.0) };
    }
}

pub struct AudioSource {
    format: AudioFormat,
    decoder: Option<Decoder>,
    queue: VecDeque<f32>,
    policy: AudioJitterPolicy,
    /// Nanoseconds (any monotonic origin) at which the previous packet arrived.
    last_arrival_ns: Option<u64>,
    expected_sequence: Option<u32>,
    lost_packets: u32,
    clock_offset: Option<i64>,
    output_seconds: f64,
    stats_start_ns: Option<u64>,
    stats_bytes: usize,
    server_sum_ms: f64,
    timed_packets: usize,
    network_sum_ms: f64,
    network_count: usize,
    last_send_time: Option<u64>,
    max_send_gap_ns: u64,
    max_arrival_gap_ns: u64,
    latest_stats: Option<AudioStats>,
}

impl AudioSource {
    /// Fails when the format cannot be played (another rate than 48 kHz, more than two channels).
    pub fn new(format: AudioFormat) -> Result<Self, String> {
        if format.sample_rate != i64::from(SAMPLE_RATE) {
            return Err(format!("unsupported sample rate {}", format.sample_rate));
        }
        if !(1..=2).contains(&format.channel_count) {
            return Err(format!("unsupported channel count {}", format.channel_count));
        }
        let decoder = match format.codec {
            AudioCodecKind::Opus => {
                let mut error = 0;
                let decoder = unsafe { opus_decoder_create(SAMPLE_RATE as i32, format.channel_count as i32, &mut error) };
                if decoder.is_null() || error != 0 {
                    return Err(format!("cannot create the Opus decoder ({error})"));
                }
                Some(Decoder(decoder))
            }
            AudioCodecKind::Pcm16 => None,
        };
        Ok(Self {
            format,
            decoder,
            queue: VecDeque::new(),
            policy: AudioJitterPolicy::new(None),
            last_arrival_ns: None,
            expected_sequence: None,
            lost_packets: 0,
            clock_offset: None,
            output_seconds: 0.0,
            stats_start_ns: None,
            stats_bytes: 0,
            server_sum_ms: 0.0,
            timed_packets: 0,
            network_sum_ms: 0.0,
            network_count: 0,
            last_send_time: None,
            max_send_gap_ns: 0,
            max_arrival_gap_ns: 0,
            latest_stats: None,
        })
    }

    /// What the servers send as Opus: 48 kHz stereo.
    pub fn opus_stereo() -> Result<Self, String> {
        Self::new(AudioFormat { codec: AudioCodecKind::Opus, sample_rate: i64::from(SAMPLE_RATE), channel_count: 2, frames_per_packet: 480 })
    }

    pub fn format(&self) -> &AudioFormat {
        &self.format
    }

    pub fn policy(&self) -> &AudioJitterPolicy {
        &self.policy
    }

    pub fn lost_packets(&self) -> u32 {
        self.lost_packets
    }

    pub fn queued_seconds(&self) -> f64 {
        (self.queue.len() / CHANNELS) as f64 / f64::from(SAMPLE_RATE)
    }

    pub fn set_clock_offset(&mut self, offset: Option<i64>) {
        self.clock_offset = offset;
    }

    pub fn set_output_latency(&mut self, seconds: f64) {
        self.output_seconds = seconds.max(0.0);
    }

    pub fn stats(&self) -> Option<AudioStats> {
        self.latest_stats
    }

    /// A packet arrived at `now` seconds. Returns false when it could not be decoded (it is dropped).
    pub fn push(&mut self, packet: &AudioPacket, now: f64) -> bool {
        self.push_at(packet, (now.max(0.0) * 1e9).round() as u64).0
    }

    /// A packet arrived at `now_ns` nanoseconds; returns whether it decoded and any 1-second stats snapshot produced.
    pub fn push_at(&mut self, packet: &AudioPacket, now_ns: u64) -> (bool, Option<AudioStats>) {
        self.record_packet(packet, now_ns);
        let published = self.publish_stats_if_due(now_ns);
        let Some(samples) = self.decode(packet) else { return (false, published) };
        match self.expected_sequence {
            Some(expected) if packet.sequence != expected => self.lost_packets += packet.sequence.wrapping_sub(expected).min(1000),
            _ => {}
        }
        self.expected_sequence = Some(packet.sequence.wrapping_add(1));
        let since = self.last_arrival_ns.map_or(0.0, |previous| now_ns.saturating_sub(previous) as f64 / 1e9);
        self.last_arrival_ns = Some(now_ns);
        let packet_seconds = (samples.len() / CHANNELS) as f64 / f64::from(SAMPLE_RATE);
        if self.queued_seconds() > MAX_QUEUED_SECONDS {
            self.queue.clear();
            self.policy.reset();
        }
        match self.policy.decide(self.queued_seconds(), packet_seconds, since) {
            Decision::Drop => {}
            Decision::Schedule | Decision::ScheduleAndStart => self.queue.extend(samples),
        }
        (true, published)
    }

    fn record_packet(&mut self, packet: &AudioPacket, now_ns: u64) {
        if self.stats_start_ns.is_none() {
            self.stats_start_ns = Some(now_ns);
        }
        self.stats_bytes += packet.data.len();
        self.server_sum_ms += (i128::from(packet.send_time) - i128::from(packet.capture_time)) as f64 / 1_000_000.0;
        self.timed_packets += 1;
        if let Some(offset) = self.clock_offset {
            self.network_sum_ms += (i128::from(now_ns) - (i128::from(packet.send_time) - i128::from(offset))) as f64 / 1_000_000.0;
            self.network_count += 1;
        }
        if let Some(last_send) = self.last_send_time && packet.send_time > last_send {
            self.max_send_gap_ns = self.max_send_gap_ns.max(packet.send_time - last_send);
        }
        if let Some(last_arrival) = self.last_arrival_ns && now_ns >= last_arrival {
            self.max_arrival_gap_ns = self.max_arrival_gap_ns.max(now_ns - last_arrival);
        }
        self.last_send_time = Some(packet.send_time);
    }

    fn publish_stats_if_due(&mut self, now_ns: u64) -> Option<AudioStats> {
        let start = self.stats_start_ns?;
        let elapsed_ns = now_ns.saturating_sub(start);
        if elapsed_ns < STATS_INTERVAL_NS {
            return None;
        }
        let seconds = elapsed_ns as f64 / 1e9;
        let stats = AudioStats {
            codec: self.format.codec,
            kilobits_per_second: (self.stats_bytes * 8) as f64 / seconds / 1000.0,
            buffer_milliseconds: self.queued_seconds() * 1000.0,
            output_milliseconds: self.output_seconds * 1000.0,
            server_milliseconds: self.server_sum_ms / (self.timed_packets.max(1) as f64),
            network_milliseconds: (self.network_count > 0).then(|| self.network_sum_ms / (self.network_count as f64)),
            max_send_gap_milliseconds: self.max_send_gap_ns as f64 / 1_000_000.0,
            max_arrival_gap_milliseconds: self.max_arrival_gap_ns as f64 / 1_000_000.0,
            margin_milliseconds: self.policy.margin().unwrap_or(0.0) * 1000.0,
            dropped_packets: i64::from(self.policy.dropped_packets()),
            underruns: i64::from(self.policy.underruns()),
        };
        self.latest_stats = Some(stats);
        self.stats_start_ns = Some(now_ns);
        self.stats_bytes = 0;
        self.server_sum_ms = 0.0;
        self.timed_packets = 0;
        self.network_sum_ms = 0.0;
        self.network_count = 0;
        self.max_send_gap_ns = 0;
        self.max_arrival_gap_ns = 0;
        Some(stats)
    }

    /// Adds the next `out.len() / 2` frames to `out` (interleaved stereo) while playing. Running dry is an underrun:
    /// playing stops until the queue has filled to the margin again.
    pub fn mix_into(&mut self, out: &mut [f32]) {
        if !self.policy.is_playing() {
            return;
        }
        let wanted = out.len();
        let available = self.queue.len().min(wanted);
        for (target, sample) in out.iter_mut().zip(self.queue.drain(..available)) {
            *target += sample;
        }
        if available < wanted {
            self.policy.underrun();
        }
    }

    fn decode(&mut self, packet: &AudioPacket) -> Option<Vec<f32>> {
        let frames = usize::from(packet.frame_count);
        if frames == 0 || frames > MAX_FRAMES {
            return None;
        }
        let channels = self.format.channel_count as usize;
        let mut samples = vec![0.0f32; frames * channels];
        match (packet.codec, &self.decoder) {
            (AudioCodecKind::Opus, Some(decoder)) => {
                let decoded = unsafe {
                    opus_decode_float(decoder.0, packet.data.as_ptr(), packet.data.len() as i32, samples.as_mut_ptr(), frames as i32, 0)
                };
                if decoded <= 0 {
                    return None;
                }
                samples.truncate(decoded as usize * channels);
            }
            (AudioCodecKind::Pcm16, None) => {
                if packet.data.len() < frames * channels * 2 {
                    return None;
                }
                for (sample, bytes) in samples.iter_mut().zip(packet.data.as_chunks::<2>().0) {
                    *sample = f32::from(i16::from_le_bytes(*bytes)) / 32768.0;
                }
            }
            _ => return None,
        }
        if channels == 1 {
            samples = samples.into_iter().flat_map(|sample| [sample, sample]).collect();
        }
        Some(samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unsafe_libopus::{OPUS_APPLICATION_RESTRICTED_LOWDELAY, opus_encode_float, opus_encoder_create, opus_encoder_destroy};

    const PACKET_FRAMES: usize = 480;

    fn pcm_packet(sequence: u32, value: i16, frames: usize) -> AudioPacket {
        let data = std::iter::repeat_n(value.to_le_bytes(), frames * 2).flatten().collect();
        AudioPacket { sequence, capture_time: 0, send_time: 0, codec: AudioCodecKind::Pcm16, frame_count: frames as u16, data }
    }

    fn pcm_source() -> AudioSource {
        AudioSource::new(AudioFormat { codec: AudioCodecKind::Pcm16, sample_rate: 48_000, channel_count: 2, frames_per_packet: 480 }).unwrap()
    }

    #[test]
    fn formats_that_cannot_be_played_are_refused() {
        let format = AudioFormat { codec: AudioCodecKind::Pcm16, sample_rate: 44_100, channel_count: 2, frames_per_packet: 441 };
        assert!(AudioSource::new(format).is_err());
        assert!(AudioSource::new(AudioFormat { sample_rate: 48_000, channel_count: 6, ..format }).is_err());
    }

    #[test]
    fn nothing_plays_until_the_margin_is_queued_then_it_plays_in_order() {
        let mut source = pcm_source();
        let mut out = vec![0.0; 960];
        // The margin starts at one packet: it is queued after the first packet, so playing starts with the second.
        assert!(source.push(&pcm_packet(0, 16384, PACKET_FRAMES), 0.0));
        assert!(!source.policy().is_playing());
        source.mix_into(&mut out);
        assert!(out.iter().all(|sample| *sample == 0.0));
        assert!(source.push(&pcm_packet(1, 16384, PACKET_FRAMES), 0.01));
        assert!(source.policy().is_playing());
        source.mix_into(&mut out[..480]);
        assert!(out[..480].iter().all(|sample| (*sample - 0.5).abs() < 1e-6));
        assert!(out[480..].iter().all(|sample| *sample == 0.0));
        assert!((source.queued_seconds() - 0.015).abs() < 1e-9);
    }

    #[test]
    fn running_dry_is_an_underrun_and_the_margin_grows() {
        let mut source = pcm_source();
        source.push(&pcm_packet(0, 1000, PACKET_FRAMES), 0.0);
        source.push(&pcm_packet(1, 1000, PACKET_FRAMES), 0.01);
        let mut out = vec![0.0; 4 * PACKET_FRAMES * 2];
        source.mix_into(&mut out);
        assert!(!source.policy().is_playing());
        // The next packet comes soon: that was an underrun, so two packets are queued before playing resumes.
        source.push(&pcm_packet(2, 1000, PACKET_FRAMES), 0.03);
        assert_eq!(source.policy().underruns(), 1);
        source.push(&pcm_packet(3, 1000, PACKET_FRAMES), 0.04);
        assert!(!source.policy().is_playing());
        source.push(&pcm_packet(4, 1000, PACKET_FRAMES), 0.05);
        assert!(source.policy().is_playing());
    }

    #[test]
    fn mono_is_played_on_both_channels() {
        let mut source =
            AudioSource::new(AudioFormat { codec: AudioCodecKind::Pcm16, sample_rate: 48_000, channel_count: 1, frames_per_packet: 480 }).unwrap();
        let data: Vec<u8> = [8192i16, -8192].iter().flat_map(|sample| sample.to_le_bytes()).collect();
        for sequence in 0..2 {
            source.push(&AudioPacket { sequence, capture_time: 0, send_time: 0, codec: AudioCodecKind::Pcm16, frame_count: 2, data: data.clone() }, f64::from(sequence) * 0.01);
        }
        let mut out = vec![0.0; 4];
        source.mix_into(&mut out);
        assert_eq!(out, vec![0.25, 0.25, -0.25, -0.25]);
    }

    #[test]
    fn short_or_empty_packets_are_dropped() {
        let mut source = pcm_source();
        assert!(!source.push(&pcm_packet(0, 1, 0), 0.0));
        let mut short = pcm_packet(0, 1, PACKET_FRAMES);
        short.data.truncate(10);
        assert!(!source.push(&short, 0.0));
        assert_eq!(source.queued_seconds(), 0.0);
    }

    #[test]
    fn gaps_in_the_sequence_are_counted() {
        let mut source = pcm_source();
        source.push(&pcm_packet(5, 1, PACKET_FRAMES), 0.0);
        source.push(&pcm_packet(6, 1, PACKET_FRAMES), 0.01);
        source.push(&pcm_packet(9, 1, PACKET_FRAMES), 0.02);
        assert_eq!(source.lost_packets(), 2);
    }

    #[test]
    fn opus_packets_decode_to_the_tone_that_was_encoded() {
        let mut source = AudioSource::opus_stereo().unwrap();
        let mut error = 0;
        let encoder = unsafe { opus_encoder_create(48_000, 2, OPUS_APPLICATION_RESTRICTED_LOWDELAY, &mut error) };
        assert_eq!(error, 0);
        let mut energy = 0.0;
        let mut out = vec![0.0; PACKET_FRAMES * 2];
        for packet in 0..20u32 {
            let tone: Vec<f32> = (0..PACKET_FRAMES)
                .flat_map(|frame| {
                    let index = packet as usize * PACKET_FRAMES + frame;
                    let value = (index as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.3;
                    [value, value]
                })
                .collect();
            let mut data = vec![0u8; 400];
            let length = unsafe { opus_encode_float(encoder, tone.as_ptr(), PACKET_FRAMES as i32, data.as_mut_ptr(), data.len() as i32) };
            assert!(length > 0);
            data.truncate(length as usize);
            let audio = AudioPacket { sequence: packet, capture_time: 0, send_time: 0, codec: AudioCodecKind::Opus, frame_count: PACKET_FRAMES as u16, data };
            assert!(source.push(&audio, f64::from(packet) * 0.01));
            out.fill(0.0);
            source.mix_into(&mut out);
            if packet >= 10 {
                energy += out.iter().map(|sample| sample * sample).sum::<f32>();
            }
        }
        unsafe { opus_encoder_destroy(encoder) };
        let mean = energy / (10 * PACKET_FRAMES * 2) as f32;
        assert!(mean > 0.03 && mean < 0.06, "mean square {mean}");
    }

    #[test]
    fn stats_snapshot_is_published_after_one_second_with_and_without_clock_offset() {
        let mut source = pcm_source();
        source.set_output_latency(0.012);
        let p0 = AudioPacket { capture_time: 100_000_000, send_time: 105_000_000, ..pcm_packet(0, 100, PACKET_FRAMES) };
        let (ok, stats) = source.push_at(&p0, 200_000_000);
        assert!(ok && stats.is_none());

        source.set_clock_offset(Some(1_000_000)); // server_time - client_time = +1 ms -> client send = 104 ms, 1200ms - 1104ms? Wait:
        let p1 = AudioPacket { capture_time: 1_100_000_000, send_time: 1_109_000_000, ..pcm_packet(1, 100, PACKET_FRAMES) };
        let (ok, stats) = source.push_at(&p1, 1_200_000_000);
        assert!(ok);
        let stats = stats.expect("1 second stats");
        assert!((stats.output_milliseconds - 12.0).abs() < 1e-6);
        assert!((stats.server_milliseconds - 7.0).abs() < 1e-6);
        assert!(stats.network_milliseconds.is_some());
        assert!((stats.max_arrival_gap_milliseconds - 1000.0).abs() < 1e-6);
        assert!(source.stats().is_some());

        source.set_clock_offset(None);
        let p2 = AudioPacket { capture_time: 2_100_000_000, send_time: 2_104_000_000, ..pcm_packet(2, 100, PACKET_FRAMES) };
        let (_, stats2) = source.push_at(&p2, 2_200_000_000);
        assert!(stats2.expect("second stats").network_milliseconds.is_none());
    }
}
