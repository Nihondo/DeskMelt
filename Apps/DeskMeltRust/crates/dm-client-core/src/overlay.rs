//! `DMClient/OverlayContent.swift`: the statistics overlay of a remote window as labelled lines. The connection builds
//! it from the client's and the server's statistics; the window only draws it. The sentences are the Mac client's, in
//! English and in Japanese (`DMLocalization`), so that both clients read alike.

use dm_protocol::{AudioCodecKind, EncodingProfile, Rect, ServerStreamStats, VideoCodec};

/// The language of the sentences. The client crate chooses it from the user's UI language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    Japanese,
}

impl Language {
    /// The language of the sentences for the user's UI languages, most preferred first (language tags such as `ja-JP`; the
    /// Windows client's `GetUserPreferredUILanguages`, Android's `LocaleList`): the first one there is a catalog for, else
    /// English.
    pub fn choosing(preferred: &[String]) -> Self {
        match dm_core::localization::choose(preferred, &["en", "ja"]) {
            Some(1) => Self::Japanese,
            _ => Self::English,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Normal,
    Warning,
    Critical,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub label: String,
    pub text: String,
    pub severity: Severity,
}

/// What the client measures of one stream (`StreamStats`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamStats {
    pub frames_per_second: f64,
    pub megabits_per_second: f64,
    /// Capture on the server → picture handed to the decoder, in milliseconds. None until the clocks are synchronised.
    pub latency_milliseconds: Option<f64>,
    pub pixel_width: i64,
    pub pixel_height: i64,
}

/// What the audio player measures (`HostAudioPlayer.Stats`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioStats {
    pub codec: AudioCodecKind,
    pub kilobits_per_second: f64,
    pub buffer_milliseconds: f64,
    pub output_milliseconds: f64,
    /// From the capture of a packet's first sample until the server sent it.
    pub server_milliseconds: f64,
    /// From the server sending a packet until it arrives here. None until the server's clock offset is known.
    pub network_milliseconds: Option<f64>,
    pub max_send_gap_milliseconds: f64,
    pub max_arrival_gap_milliseconds: f64,
    /// What the jitter policy keeps queued when a packet arrives.
    pub margin_milliseconds: f64,
    pub dropped_packets: i64,
    pub underruns: i64,
}

/// Codec, size, frame rate, bit rate, latency and round trip as the client sees them (`client`), the server's own
/// statistics (`server`, `network`, `diagnostics`), sound (`audio`) and the one-line `summary` of the compact style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverlayContent {
    pub client: Option<Line>,
    pub server: Option<Line>,
    pub network: Option<Line>,
    /// Dirty rectangles and capture geometry; hidden unless enabled in the settings.
    pub diagnostics: Option<Line>,
    pub audio: Option<Line>,
    pub summary: Option<Line>,
    pub is_compact: bool,
}

impl OverlayContent {
    /// The lines to draw: the summary alone when compact.
    pub fn lines(&self) -> Vec<&Line> {
        let all = if self.is_compact {
            vec![&self.summary]
        } else {
            vec![&self.client, &self.server, &self.network, &self.diagnostics, &self.audio]
        };
        all.into_iter().flatten().collect()
    }

    /// Plain text, one labelled line each.
    pub fn text(&self) -> String {
        self.lines().iter().map(|line| format!("{}  {}", line.label, line.text)).collect::<Vec<_>>().join("\n")
    }
}

fn tr(language: Language, english: &'static str) -> &'static str {
    crate::localized::tr(language, english)
}

fn sentence(language: Language, english: &str, arguments: &[(&str, String)]) -> String {
    crate::localized::text(language, english, arguments)
}

fn latency_severity(latency: Option<f64>) -> Severity {
    match latency.unwrap_or(0.0) {
        value if value >= 100.0 => Severity::Critical,
        value if value >= 50.0 => Severity::Warning,
        _ => Severity::Normal,
    }
}

fn milliseconds(value: Option<f64>) -> String {
    value.map_or_else(|| "–".to_string(), |value| format!("{value:.0} ms"))
}

/// C's `%g` for the scales the servers report (1, 1.5, 2, …).
fn scale_text(scale: f64) -> String {
    format!("{scale}")
}

// parity: P-overlay
pub fn summary_line(stats: &StreamStats, language: Language) -> Line {
    let latency = stats.latency_milliseconds.map_or_else(|| "–".to_string(), |value| format!("{value:.0}"));
    Line {
        label: tr(language, "Summary").into(),
        text: format!("{:.0} fps  {latency} ms", stats.frames_per_second),
        severity: latency_severity(stats.latency_milliseconds),
    }
}

pub fn client_line(
    stats: &StreamStats,
    encoding: &EncodingProfile,
    round_trip_milliseconds: Option<f64>,
    language: Language,
) -> Line {
    let codec = format!(
        "{}{}",
        match encoding.codec {
            VideoCodec::Hevc => "HEVC",
            VideoCodec::H264 => "H264",
        },
        if encoding.low_latency { " LL" } else { "" }
    );
    let latency = milliseconds(stats.latency_milliseconds);
    let round_trip = milliseconds(round_trip_milliseconds);
    let text = sentence(
        language,
        "{codec} {width}x{height}  {fps} fps  {mbps} Mbps  latency {latency}  rtt {round_trip}",
        &[
            ("codec", codec),
            ("width", stats.pixel_width.to_string()),
            ("height", stats.pixel_height.to_string()),
            ("fps", format!("{:.0}", stats.frames_per_second)),
            ("mbps", format!("{:.1}", stats.megabits_per_second)),
            ("latency", latency),
            ("round_trip", round_trip),
        ],
    );
    Line { label: tr(language, "Client").into(), text, severity: latency_severity(stats.latency_milliseconds) }
}

fn rect_text(rect: Option<&Rect>) -> String {
    rect.map_or_else(
        || "–".to_string(),
        |rect| {
            format!("({:.0},{:.0} {:.0}x{:.0})", rect.origin.x, rect.origin.y, rect.size.width, rect.size.height)
        },
    )
}

/// The server's, network and diagnostics lines from one `serverStats`.
pub fn server_lines(stats: &ServerStreamStats, language: Language) -> (Line, Line, Line) {
    let per_second = |count: i64| count as f64 / stats.interval.max(0.001);
    let server_text = sentence(
        language,
        "@{scale}x  captured {captured}  unchanged {unchanged}  skipped {skipped}  sent {sent} /s  encode {encode} ms (max {encode_max})  changed {changed}%",
        &[
            ("scale", scale_text(stats.scale)),
            ("captured", format!("{:.0}", per_second(stats.captured_frames))),
            ("unchanged", format!("{:.0}", per_second(stats.unchanged_frames))),
            ("skipped", format!("{:.0}", per_second(stats.skipped_frames))),
            ("sent", format!("{:.0}", per_second(stats.sent_frames))),
            ("encode", format!("{:.1}", stats.average_encode_milliseconds)),
            ("encode_max", format!("{:.1}", stats.max_encode_milliseconds)),
            ("changed", format!("{:.1}", stats.changed_area * 100.0)),
        ],
    );
    let server = Line {
        label: tr(language, "Server").into(),
        text: server_text,
        severity: if stats.skipped_frames > 0 { Severity::Warning } else { Severity::Normal },
    };
    let queue = stats.queue_delay_milliseconds.unwrap_or(0.0);
    let base = milliseconds(stats.base_round_trip_milliseconds);
    let queued = milliseconds(stats.queue_delay_milliseconds);
    let network_text = sentence(
        language,
        "target {mbps} Mbps  base rtt {base}  queue {queued}",
        &[("mbps", format!("{:.1}", stats.bit_rate as f64 / 1e6)), ("base", base), ("queued", queued)],
    );
    let network = Line {
        label: tr(language, "Network").into(),
        text: network_text,
        severity: if queue > 100.0 {
            Severity::Critical
        } else if queue > 40.0 {
            Severity::Warning
        } else {
            Severity::Normal
        },
    };
    let union = rect_text(stats.last_dirty_union.as_ref());
    let source = rect_text(stats.source_rect.as_ref());
    let diagnostics_text = sentence(
        language,
        "dirty {count} in {union}  frame {width}x{height}  source {source}",
        &[
            ("count", stats.last_dirty_count.to_string()),
            ("union", union),
            ("width", stats.pixel_width.to_string()),
            ("height", stats.pixel_height.to_string()),
            ("source", source),
        ],
    );
    let diagnostics = Line {
        label: tr(language, "Diagnostics").into(),
        text: diagnostics_text,
        severity: Severity::Normal,
    };
    (server, network, diagnostics)
}

fn audio_delay(stats: &AudioStats, language: Language) -> String {
    let parts = [
        ("server", format!("{:.0}", stats.server_milliseconds)),
        ("buffer", format!("{:.0}", stats.buffer_milliseconds)),
        ("output", format!("{:.0}", stats.output_milliseconds)),
    ];
    let Some(network) = stats.network_milliseconds else {
        return sentence(language, "server {server} ms  buffer {buffer} ms  output {output} ms", &parts);
    };
    let total = stats.server_milliseconds + network + stats.buffer_milliseconds + stats.output_milliseconds;
    let mut arguments = parts.to_vec();
    arguments.extend([("total", format!("{total:.0}")), ("network", format!("{network:.0}"))]);
    sentence(
        language,
        "delay {total} ms (server {server} + network {network} + buffer {buffer} + output {output})",
        &arguments,
    )
}

/// `previous`: the statistics a second earlier, to flag packets dropped or run out since then.
pub fn audio_line(stats: &AudioStats, previous: Option<&AudioStats>, language: Language) -> Line {
    let is_growing = previous
        .is_some_and(|previous| stats.dropped_packets > previous.dropped_packets || stats.underruns > previous.underruns);
    let codec = match stats.codec {
        AudioCodecKind::Opus => "opus",
        AudioCodecKind::Pcm16 => "pcm16",
    };
    let delay = audio_delay(stats, language);
    let text = sentence(
        language,
        "{codec} {kbps} kbps  {delay}  max gap sent {sent_gap} / arrived {arrival_gap} ms  margin {margin} ms  dropped {dropped}  underruns {underruns}",
        &[
            ("codec", codec.to_string()),
            ("kbps", format!("{:.0}", stats.kilobits_per_second)),
            ("delay", delay),
            ("sent_gap", format!("{:.0}", stats.max_send_gap_milliseconds)),
            ("arrival_gap", format!("{:.0}", stats.max_arrival_gap_milliseconds)),
            ("margin", format!("{:.0}", stats.margin_milliseconds)),
            ("dropped", stats.dropped_packets.to_string()),
            ("underruns", stats.underruns.to_string()),
        ],
    );
    Line {
        label: tr(language, "Audio").into(),
        text,
        severity: if is_growing { Severity::Warning } else { Severity::Normal },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The English lines of `Tests/Fixtures/client/overlay.json`, written by the Swift `OverlayFixtureTests` (the Mac
    /// client is the reference).
    #[test]
    fn the_english_lines_are_the_mac_clients() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/overlay.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let number = |value: &serde_json::Value, key: &str| value[key].as_f64().unwrap_or(0.0);
        let stream = |s: &serde_json::Value| StreamStats {
            frames_per_second: number(s, "framesPerSecond"),
            megabits_per_second: number(s, "megabitsPerSecond"),
            latency_milliseconds: s["latencyMilliseconds"].as_f64(),
            pixel_width: s["pixelWidth"].as_i64().unwrap(),
            pixel_height: s["pixelHeight"].as_i64().unwrap(),
        };
        let audio = |a: &serde_json::Value| (!a.is_null()).then(|| AudioStats {
            codec: serde_json::from_value(a["codec"].clone()).unwrap(),
            kilobits_per_second: number(a, "kilobitsPerSecond"),
            buffer_milliseconds: number(a, "bufferMilliseconds"),
            output_milliseconds: number(a, "outputMilliseconds"),
            server_milliseconds: number(a, "serverMilliseconds"),
            network_milliseconds: a["networkMilliseconds"].as_f64(),
            max_send_gap_milliseconds: number(a, "maxSendGapMilliseconds"),
            max_arrival_gap_milliseconds: number(a, "maxArrivalGapMilliseconds"),
            margin_milliseconds: number(a, "marginMilliseconds"),
            dropped_packets: a["droppedPackets"].as_i64().unwrap(),
            underruns: a["underruns"].as_i64().unwrap(),
        });
        let cases = fixture["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 13);
        for (index, case) in cases.iter().enumerate() {
            let lines = match case["kind"].as_str().unwrap() {
                "summary" => vec![summary_line(&stream(&case["stats"]), Language::English)],
                "client" => vec![client_line(&stream(&case["stats"]), &serde_json::from_value(case["encoding"].clone()).unwrap(),
                                             case["roundTrip"].as_f64(), Language::English)],
                "server" => {
                    let (server, network, diagnostics) =
                        server_lines(&serde_json::from_value(case["serverStats"].clone()).unwrap(), Language::English);
                    vec![server, network, diagnostics]
                }
                _ => vec![audio_line(&audio(&case["audio"]).unwrap(), audio(&case["previous"]).as_ref(), Language::English)],
            };
            let got: Vec<_> = lines.iter().map(|line| serde_json::json!({
                "label": line.label, "text": line.text,
                "severity": match line.severity { Severity::Normal => "normal", Severity::Warning => "warning", Severity::Critical => "critical" },
            })).collect();
            assert_eq!(serde_json::Value::Array(got), case["expected"], "case {index}");
        }
    }
    use dm_protocol::Scale;

    fn stats(latency: Option<f64>) -> StreamStats {
        StreamStats {
            frames_per_second: 59.6,
            megabits_per_second: 12.34,
            latency_milliseconds: latency,
            pixel_width: 2560,
            pixel_height: 1440,
        }
    }

    #[test]
    fn the_summary_is_fps_and_latency_with_the_severity_of_the_latency() {
        let line = summary_line(&stats(Some(23.4)), Language::English);
        assert_eq!((line.label.as_str(), line.text.as_str(), line.severity), ("Summary", "60 fps  23 ms", Severity::Normal));
        assert_eq!(summary_line(&stats(Some(50.0)), Language::English).severity, Severity::Warning);
        assert_eq!(summary_line(&stats(Some(99.9)), Language::English).severity, Severity::Warning);
        assert_eq!(summary_line(&stats(Some(100.0)), Language::English).severity, Severity::Critical);
        let unknown = summary_line(&stats(None), Language::Japanese);
        assert_eq!((unknown.label.as_str(), unknown.text.as_str()), ("概要", "60 fps  – ms"));
    }

    #[test]
    fn the_client_line_names_codec_size_rates_and_round_trip() {
        let encoding = EncodingProfile { codec: VideoCodec::H264, low_latency: true, scale: Scale::Native, max_frame_rate: 60 };
        let line = client_line(&stats(Some(31.0)), &encoding, Some(4.4), Language::English);
        assert_eq!(line.text, "H264 LL 2560x1440  60 fps  12.3 Mbps  latency 31 ms  rtt 4 ms");
        let japanese = client_line(&stats(None), &encoding, None, Language::Japanese);
        assert_eq!(japanese.text, "H264 LL 2560x1440  60 fps  12.3 Mbps  遅延 –  往復 –");
        let hevc = EncodingProfile { codec: VideoCodec::Hevc, low_latency: false, ..encoding };
        assert!(client_line(&stats(None), &hevc, None, Language::English).text.starts_with("HEVC 2560x1440"));
    }

    fn server_stats() -> ServerStreamStats {
        ServerStreamStats {
            stream_id: 1,
            interval: 2.0,
            captured_frames: 120,
            skipped_frames: 0,
            sent_frames: 100,
            average_encode_milliseconds: 3.4,
            max_encode_milliseconds: 7.5,
            changed_area: 0.256,
            pixel_width: 1920,
            pixel_height: 1080,
            scale: 1.5,
            bit_rate: 8_500_000,
            base_round_trip_milliseconds: Some(3.0),
            queue_delay_milliseconds: Some(45.0),
            unchanged_frames: 20,
            last_dirty_union: Some(Rect::new(10.0, 20.0, 300.0, 200.0)),
            last_dirty_count: 3,
            source_rect: None,
        }
    }

    #[test]
    fn the_server_lines_are_per_second_and_flag_trouble() {
        let (server, network, diagnostics) = server_lines(&server_stats(), Language::English);
        assert_eq!(
            server.text,
            "@1.5x  captured 60  unchanged 10  skipped 0  sent 50 /s  encode 3.4 ms (max 7.5)  changed 25.6%"
        );
        assert_eq!(server.severity, Severity::Normal);
        assert_eq!(network.text, "target 8.5 Mbps  base rtt 3 ms  queue 45 ms");
        assert_eq!(network.severity, Severity::Warning);
        assert_eq!(diagnostics.text, "dirty 3 in (10,20 300x200)  frame 1920x1080  source –");

        let mut troubled = server_stats();
        troubled.skipped_frames = 2;
        troubled.queue_delay_milliseconds = Some(150.0);
        let (server, network, _) = server_lines(&troubled, Language::Japanese);
        assert_eq!(server.severity, Severity::Warning);
        assert_eq!(network.severity, Severity::Critical);
        assert_eq!((server.label.as_str(), network.label.as_str()), ("サーバ", "ネットワーク"));
        assert!(server.text.starts_with("@1.5x  取得 60  変化なし 10  スキップ 1  送信 50 /秒"));
        let (_, network, _) = server_lines(&ServerStreamStats { queue_delay_milliseconds: None, ..server_stats() }, Language::English);
        assert_eq!((network.text.as_str(), network.severity), ("target 8.5 Mbps  base rtt 3 ms  queue –", Severity::Normal));
    }

    fn audio(network: Option<f64>) -> AudioStats {
        AudioStats {
            codec: AudioCodecKind::Opus,
            kilobits_per_second: 127.6,
            buffer_milliseconds: 20.0,
            output_milliseconds: 10.0,
            server_milliseconds: 12.0,
            network_milliseconds: network,
            max_send_gap_milliseconds: 11.0,
            max_arrival_gap_milliseconds: 25.0,
            margin_milliseconds: 20.0,
            dropped_packets: 1,
            underruns: 0,
        }
    }

    #[test]
    fn the_audio_line_totals_the_delay_once_the_clock_offset_is_known() {
        let line = audio_line(&audio(Some(8.0)), None, Language::English);
        assert_eq!(
            line.text,
            "opus 128 kbps  delay 50 ms (server 12 + network 8 + buffer 20 + output 10)  max gap sent 11 / arrived 25 ms  margin 20 ms  dropped 1  underruns 0"
        );
        assert_eq!(line.severity, Severity::Normal);
        let early = audio_line(&audio(None), None, Language::English);
        assert!(early.text.contains("server 12 ms  buffer 20 ms  output 10 ms"));
        let japanese = audio_line(&audio(Some(8.0)), None, Language::Japanese);
        assert!(japanese.text.contains("遅延 50 ms（サーバ 12 + 通信 8 + バッファ 20 + 出力 10）"));
        assert!(japanese.text.ends_with("破棄 1  バッファ切れ 0"));
    }

    #[test]
    fn the_audio_line_warns_while_drops_or_underruns_grow() {
        let before = audio(None);
        assert_eq!(audio_line(&before, Some(&before), Language::English).severity, Severity::Normal);
        let worse = AudioStats { underruns: 1, ..before };
        assert_eq!(audio_line(&worse, Some(&before), Language::English).severity, Severity::Warning);
        let more_dropped = AudioStats { dropped_packets: 2, ..before };
        assert_eq!(audio_line(&more_dropped, Some(&before), Language::English).severity, Severity::Warning);
    }

    #[test]
    fn compact_shows_only_the_summary() {
        let mut content = OverlayContent {
            summary: Some(summary_line(&stats(Some(10.0)), Language::English)),
            client: Some(Line { label: "Client".into(), text: "x".into(), severity: Severity::Normal }),
            is_compact: true,
            ..Default::default()
        };
        assert_eq!(content.text(), "Summary  60 fps  10 ms");
        content.is_compact = false;
        assert_eq!(content.text(), "Client  x");
        assert_eq!(content.lines().len(), 1);
    }

    #[test]
    fn the_language_is_the_first_preferred_one_with_a_catalog() {
        let tags = |list: &[&str]| list.iter().map(|tag| tag.to_string()).collect::<Vec<_>>();
        assert_eq!(Language::choosing(&tags(&["ja-JP", "en-US"])), Language::Japanese);
        assert_eq!(Language::choosing(&tags(&["fr-FR", "ja"])), Language::Japanese);
        assert_eq!(Language::choosing(&tags(&["en-GB", "ja-JP"])), Language::English);
        assert_eq!(Language::choosing(&tags(&["fr-FR"])), Language::English);
        assert_eq!(Language::choosing(&[]), Language::English);
    }
}
