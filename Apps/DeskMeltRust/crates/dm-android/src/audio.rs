//! The server's sound on Android (A-01, S-A4): `dm_client_core::playback::AudioSource` (Opus decoding and the jitter
//! policy, shared with the Windows client) played by one AAudio output stream.
//!
//! Packets arrive on the driver's thread (`AudioOut::packet`); AAudio's own thread calls the data callback, which takes
//! what it needs with `AudioSource::mix_into`. The stream is 48 kHz stereo float, shared mode, low latency; Android
//! converts to the device's own rate. When the route changes (a headset, Bluetooth) AAudio disconnects the stream: the
//! next packet opens a new one.

/// What the output did, for the probe screen.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct AudioSummary {
    /// The format the server announced, once it has (`Opus 48000 Hz 2 ch`).
    pub format: Option<String>,
    /// The AAudio stream as opened (`shared, low latency, 192 frames per burst, buffer 384`), once it is.
    pub stream: Option<String>,
    pub packets: u64,
    pub packets_not_decoded: u64,
    pub lost_packets: u32,
    /// Seconds of sound waiting to be played, in milliseconds.
    pub queued_ms: f64,
    /// The jitter policy has started playing.
    pub is_playing: bool,
    /// Calls of the device's data callback, and the ones that found the source busy (the driver's thread was putting a
    /// packet in) and waited for it.
    pub callbacks: u64,
    pub contended_callbacks: u64,
    /// AAudio's own count of buffers it had to fill with silence.
    pub underruns: i32,
    pub restarts: u64,
    pub last_error: Option<String>,
}

#[cfg(target_os = "android")]
pub use imp::AudioOut;

#[cfg(not(target_os = "android"))]
pub use stub::AudioOut;

#[cfg(not(target_os = "android"))]
mod stub {
    use dm_protocol::{AudioFormat, AudioPacket};

    use super::AudioSummary;

    /// There is no sound output off Android.
    #[derive(Default)]
    pub struct AudioOut;

    impl AudioOut {
        pub fn new() -> Self {
            Self
        }
        pub fn started(&self, _format: AudioFormat) {}
        pub fn ended(&self) {}
        pub fn set_silent(&self, _is_silent: bool) {}
        pub fn packet(&self, _packet: &AudioPacket) -> Option<dm_client_core::overlay::AudioStats> { None }
        pub fn set_clock_offset(&self, _offset: Option<i64>) {}
        pub fn summary(&self) -> AudioSummary {
            AudioSummary::default()
        }
        pub fn stop(&self) {}
    }
}

#[cfg(target_os = "android")]
mod imp {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    use dm_client_core::clock;
    use dm_client_core::playback::{AudioSource, CHANNELS, SAMPLE_RATE};
    use dm_protocol::{AudioFormat, AudioPacket};
    use ndk::audio::{
        AudioCallbackResult, AudioDirection, AudioFormat as DeviceFormat, AudioPerformanceMode, AudioSharingMode, AudioStream,
        AudioStreamBuilder, AudioUsage,
    };

    use super::AudioSummary;

    /// What the callback and the driver's thread share.
    #[derive(Default)]
    struct Shared {
        source: Mutex<Option<AudioSource>>,
        callbacks: AtomicU64,
        contended_callbacks: AtomicU64,
        packets: AtomicU64,
        packets_not_decoded: AtomicU64,
        restarts: AtomicU64,
        /// AAudio reported the stream gone (the route changed): the next packet opens another one.
        is_stream_lost: AtomicBool,
        last_error: Mutex<Option<String>>,
        format: Mutex<Option<String>>,
    }

    /// An AAudio stream may be started, stopped and queried from any thread, but the binding does not say so.
    struct Stream(AudioStream);

    // SAFETY: AAudio documents its stream functions as thread safe; the callbacks it holds are `Send`.
    unsafe impl Send for Stream {}

    /// What decides whether there is an output. Its lock is held while the output is opened or closed: the driver's thread
    /// (`started`, `packet`) and the app (`set_silent`) both do that.
    #[derive(Default)]
    struct Wanted {
        /// The format the server announced, while it sends sound.
        format: Option<AudioFormat>,
        is_silent: bool,
    }

    pub struct AudioOut {
        wanted: Mutex<Wanted>,
        shared: Arc<Shared>,
        stream: Mutex<Option<Stream>>,
        description: Mutex<Option<String>>,
        clock_offset: Mutex<Option<i64>>,
    }

    impl Default for AudioOut {
        fn default() -> Self {
            Self::new()
        }
    }

    impl AudioOut {
        pub fn new() -> Self {
            Self { wanted: Mutex::default(), shared: Arc::default(), stream: Mutex::new(None), description: Mutex::new(None), clock_offset: Mutex::new(None) }
        }

        /// The server announced its sound (again): a fresh source, and the output starts if it has not.
        pub fn started(&self, format: AudioFormat) {
            let mut wanted = self.wanted.lock().expect("wanted");
            wanted.format = Some(format);
            if !wanted.is_silent {
                self.start(format);
            }
        }

        /// Nobody watches or hears the app (or somebody does again): the output is closed and the packets are dropped in
        /// between, so that nothing old is played afterwards.
        pub fn set_silent(&self, is_silent: bool) {
            let mut wanted = self.wanted.lock().expect("wanted");
            if wanted.is_silent == is_silent {
                return;
            }
            wanted.is_silent = is_silent;
            if is_silent {
                self.close();
            } else if let Some(format) = wanted.format {
                self.start(format);
            }
        }

        fn start(&self, format: AudioFormat) {
            match AudioSource::new(format) {
                Ok(source) => {
                    log::info!("sound {:?} {} Hz {} ch, {} frames per packet", format.codec, format.sample_rate, format.channel_count, format.frames_per_packet);
                    *self.shared.format.lock().expect("format") =
                        Some(format!("{:?} {} Hz {} ch, {} frames/packet", format.codec, format.sample_rate, format.channel_count, format.frames_per_packet));
                    *self.shared.source.lock().expect("source") = Some(source);
                    *self.shared.last_error.lock().expect("error") = None;
                    self.open_stream_if_needed();
                }
                Err(error) => {
                    log::warn!("cannot play the sound: {error}");
                    *self.shared.last_error.lock().expect("error") = Some(error);
                    *self.shared.source.lock().expect("source") = None;
                }
            }
        }

        /// The server's sound ended, or the connection dropped: the output stops.
        pub fn ended(&self) {
            let mut wanted = self.wanted.lock().expect("wanted");
            wanted.format = None;
            self.close();
        }

        fn close(&self) {
            *self.shared.source.lock().expect("source") = None;
            self.close_stream();
        }

        pub fn set_clock_offset(&self, offset: Option<i64>) {
            if let Ok(mut current) = self.clock_offset.lock() { *current = offset; }
        }

        /// One packet of sound, on the driver's thread.
        pub fn packet(&self, packet: &AudioPacket) -> Option<dm_client_core::overlay::AudioStats> {
            let wanted = self.wanted.lock().expect("wanted");
            if wanted.is_silent {
                return None;
            }
            if self.shared.is_stream_lost.load(Ordering::Acquire) {
                self.shared.restarts.fetch_add(1, Ordering::Relaxed);
                self.close_stream();
                self.open_stream_if_needed();
            }
            let now = clock::now();
            let offset = self.clock_offset.lock().ok().and_then(|offset| *offset);
            let output = self.stream.lock().ok().and_then(|stream| stream.as_ref().map(|stream| f64::from(stream.0.buffer_size_in_frames()) / f64::from(stream.0.sample_rate()))).unwrap_or(0.0);
            let mut source = self.shared.source.lock().expect("source");
            if let Some(source) = source.as_mut() {
                self.shared.packets.fetch_add(1, Ordering::Relaxed);
                source.set_clock_offset(offset);
                source.set_output_latency(output);
                let (decoded, stats) = source.push_at(packet, now);
                if !decoded { self.shared.packets_not_decoded.fetch_add(1, Ordering::Relaxed); }
                return stats;
            }
            None
        }

        pub fn summary(&self) -> AudioSummary {
            let (lost_packets, queued_ms, is_playing) = self
                .shared
                .source
                .lock()
                .map(|source| {
                    source.as_ref().map_or((0, 0.0, false), |source| {
                        (source.lost_packets(), source.queued_seconds() * 1000.0, source.policy().is_playing())
                    })
                })
                .unwrap_or((0, 0.0, false));
            let underruns = self.stream.lock().ok().and_then(|stream| stream.as_ref().map(|stream| stream.0.x_run_count())).unwrap_or(0);
            AudioSummary {
                format: self.shared.format.lock().ok().and_then(|format| format.clone()),
                stream: self.description.lock().ok().and_then(|text| text.clone()),
                packets: self.shared.packets.load(Ordering::Relaxed),
                packets_not_decoded: self.shared.packets_not_decoded.load(Ordering::Relaxed),
                lost_packets,
                queued_ms,
                is_playing,
                callbacks: self.shared.callbacks.load(Ordering::Relaxed),
                contended_callbacks: self.shared.contended_callbacks.load(Ordering::Relaxed),
                underruns,
                restarts: self.shared.restarts.load(Ordering::Relaxed),
                last_error: self.shared.last_error.lock().ok().and_then(|error| error.clone()),
            }
        }

        pub fn stop(&self) {
            self.ended();
        }

        fn close_stream(&self) {
            if let Some(stream) = self.stream.lock().expect("stream").take() {
                let _ = stream.0.request_stop();
            }
            *self.description.lock().expect("description") = None;
        }

        fn open_stream_if_needed(&self) {
            let mut slot = self.stream.lock().expect("stream");
            if slot.is_some() && !self.shared.is_stream_lost.load(Ordering::Acquire) {
                return;
            }
            // A lost stream is dropped (its callbacks end) before another is opened.
            slot.take();
            self.shared.is_stream_lost.store(false, Ordering::Release);
            match open(&self.shared) {
                Ok((stream, description)) => {
                    log::info!("audio output: {description}");
                    *self.description.lock().expect("description") = Some(description);
                    *slot = Some(Stream(stream));
                }
                Err(error) => {
                    log::warn!("audio output: {error}");
                    *self.shared.last_error.lock().expect("error") = Some(error);
                }
            }
        }
    }

    fn open(shared: &Arc<Shared>) -> Result<(AudioStream, String), String> {
        let data_shared = Arc::clone(shared);
        let error_shared = Arc::clone(shared);
        let stream = AudioStreamBuilder::new()
            .map_err(|error| format!("builder: {error:?}"))?
            .direction(AudioDirection::Output)
            .format(DeviceFormat::PCM_Float)
            .channel_count(CHANNELS as i32)
            .sample_rate(SAMPLE_RATE as i32)
            .performance_mode(AudioPerformanceMode::LowLatency)
            .sharing_mode(AudioSharingMode::Shared)
            .usage(AudioUsage::Media)
            .data_callback(Box::new(move |_stream, data, frames| {
                data_shared.callbacks.fetch_add(1, Ordering::Relaxed);
                let samples = frames.max(0) as usize * CHANNELS;
                // SAFETY: AAudio hands over a buffer of `frames` frames of the float stereo format asked for.
                let out = unsafe { std::slice::from_raw_parts_mut(data.cast::<f32>(), samples) };
                out.fill(0.0);
                // The driver's thread holds the source for the length of one packet's decoding; waiting for it (as the
                // Windows client does) costs less than a period of silence. How often that happens is counted.
                let mut source = match data_shared.source.try_lock() {
                    Ok(source) => source,
                    Err(_) => {
                        data_shared.contended_callbacks.fetch_add(1, Ordering::Relaxed);
                        match data_shared.source.lock() {
                            Ok(source) => source,
                            Err(poisoned) => poisoned.into_inner(),
                        }
                    }
                };
                if let Some(source) = source.as_mut() {
                    source.mix_into(out);
                }
                drop(source);
                for sample in out.iter_mut() {
                    *sample = sample.clamp(-1.0, 1.0);
                }
                AudioCallbackResult::Continue
            }))
            .error_callback(Box::new(move |_stream, error| {
                log::warn!("audio stream error: {error:?}");
                error_shared.is_stream_lost.store(true, Ordering::Release);
            }))
            .open_stream()
            .map_err(|error| format!("open: {error:?}"))?;
        stream.request_start().map_err(|error| format!("start: {error:?}"))?;
        let description = format!(
            "{:?}, {:?}, {} Hz {} ch, {} frames per burst, buffer {}/{}",
            stream.sharing_mode(),
            stream.performance_mode(),
            stream.sample_rate(),
            stream.channel_count(),
            stream.frames_per_burst(),
            stream.buffer_size_in_frames(),
            stream.buffer_capacity_in_frames(),
        );
        Ok((stream, description))
    }
}
