//! The ring that closes while a finger stays down, as the settings show it for the chosen long press time
//! (`DMInput/LongPressRingPreview.swift`): it fills over `duration`, stays full for a moment and starts again. Android draws
//! it from here; both pass `Tests/Fixtures/input/long-press-ring-preview.json`.

/// How long the full ring stays before it empties again, in seconds.
pub const PAUSE: f64 = 0.7;

/// How much of the ring is closed (0…1) `elapsed` seconds into the animation, which repeats every `duration + PAUSE`.
// parity: P-long-press-ring-preview
pub fn progress(elapsed: f64, duration: f64) -> f64 {
    // Written as Swift's `guard duration > 0, elapsed >= 0`, so that NaN gives 0 too (`NaN.min(1.0)` is 1).
    if !(duration > 0.0 && elapsed >= 0.0) {
        return 0.0;
    }
    // Swift's `truncatingRemainder` is `%` here: both keep the sign of `elapsed`, which is never negative.
    let position = elapsed % (duration + PAUSE);
    (position / duration).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases the Swift `LongPressRingPreviewTests` write.
    #[test]
    fn the_shared_fixture() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/long-press-ring-preview.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(fixture["pause"].as_f64(), Some(PAUSE));
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() >= 40);
        for case in cases {
            let (elapsed, duration) = (case["elapsed"].as_f64().unwrap(), case["duration"].as_f64().unwrap());
            let want = case["progress"].as_f64().unwrap();
            let got = progress(elapsed, duration);
            assert!((got - want).abs() < 1e-12, "elapsed {elapsed}, duration {duration}: {got} != {want}");
        }
    }

    /// As Swift's guard: NaN is no time at all (review 88e8c73..c31532d, agy R22).
    #[test]
    fn nan_closes_nothing() {
        assert_eq!(progress(f64::NAN, 0.5), 0.0);
        assert_eq!(progress(0.3, f64::NAN), 0.0);
        assert_eq!(progress(f64::NAN, f64::NAN), 0.0);
    }
}
