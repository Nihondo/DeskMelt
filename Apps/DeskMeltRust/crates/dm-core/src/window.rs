//! Window geometry shared by the server's input and tracking code.

use dm_protocol::Rect;

/// `WindowDragDetector.isWindowMove`: a remote app moved its window under a forwarded drag (a draggable area such as
/// Chrome's tab strip, or the Windows title bar), so the drag should move the client's window instead. The window moved
/// by more than a rounding error and kept its size; a resize from the left or top edge moves the origin too.
pub fn is_window_move(start: Rect, current: Rect) -> bool {
    let moved = (current.origin.x - start.origin.x).hypot(current.origin.y - start.origin.y) >= 2.0;
    let is_same_size =
        (current.size.width - start.size.width).abs() < 1.0 && (current.size.height - start.size.height).abs() < 1.0;
    moved && is_same_size
}

/// The first matching coordinate in a signed-step scan, including `start` and `limit` when reached.
/// Failed queries, invalid directions, overflow and more than 256 candidates stop the scan.
pub fn first_hit(start: i32, limit: i32, step: i32, mut hit: impl FnMut(i32) -> Option<bool>) -> Option<i32> {
    if step == 0 || (start < limit && step < 0) || (start > limit && step > 0) { return None; }
    let mut x = start;
    for _ in 0..256 {
        if (step > 0 && x > limit) || (step < 0 && x < limit) { return None; }
        if hit(x)? { return Some(x); }
        x = x.checked_add(step)?;
    }
    None
}

/// Physical pixels of a window on a monitor with `scale` (1.0 at 96 DPI) as the points the client works in.
pub fn to_points(pixels: Rect, scale: f64) -> Rect {
    Rect::new(pixels.origin.x / scale, pixels.origin.y / scale, pixels.size.width / scale, pixels.size.height / scale)
}

/// The smallest window `resizeWindow` asks for, in points: a stage that was only briefly small (a rotation, the app
/// coming back) must not leave an app that cannot be reached.
pub const MINIMUM_RESIZE_POINTS: (f64, f64) = (320.0, 240.0);

/// The physical size a `resizeWindow` request of `requested` points leads to, or `None` when the window stays as it
/// is. Windows that cannot be resized by hand (no sizing border: games, fixed dialogs) and borderless full-screen
/// windows are left alone, since they keep drawing for the size they have (cropped content, black parts) and cannot be
/// put back by the user; the client fits the picture to its stage instead. A size the monitor's work area (`work_area`
/// pixels) cannot hold is reduced as a whole, so that the aspect ratio stays the one asked for (the client shows black
/// bars where it does not, I-39): what lies beyond the screen is not captured anyway. A stage that was only briefly
/// small keeps the window at `MINIMUM_RESIZE_POINTS` at least.
// parity: P-fit-placement
pub fn resize_target(
    requested: (f64, f64),
    scale: f64,
    is_resizable: bool,
    is_full_screen: bool,
    work_area: (i32, i32),
) -> Option<(i32, i32)> {
    if !is_resizable || is_full_screen {
        return None;
    }
    let pixels = (requested.0 * scale, requested.1 * scale);
    let factor = if pixels.0 > 0.0 && pixels.1 > 0.0 {
        (f64::from(work_area.0) / pixels.0).min(f64::from(work_area.1) / pixels.1).min(1.0)
    } else {
        1.0
    };
    // Rounding down for a reduction, so that it never ends up larger than the area.
    let fitted = |value: f64| if factor < 1.0 { (value * factor + 1e-6).floor() as i32 } else { value.round() as i32 };
    let limit = |value: f64, minimum: f64, work: i32| {
        let minimum = ((minimum * scale).round() as i32).min(work);
        fitted(value).clamp(minimum, work.max(1))
    };
    Some((limit(pixels.0, MINIMUM_RESIZE_POINTS.0, work_area.0), limit(pixels.1, MINIMUM_RESIZE_POINTS.1, work_area.1)))
}

/// Where a window of `size` pixels goes inside `work` (left, top, right, bottom) when `resizeWindow` made it that
/// size: at `home` or else `origin` where it fits, otherwise moved as little as possible, since a window that is only
/// resized would be cut at the screen's edge. Returns the new top-left corner and the place to bring the window back
/// to (`home`): the place it came from when it had to be moved, `None` when it is where it was (the same rule as the
/// Mac server's `FitPlacement`).
// parity: P-fit-placement
pub fn fit_origin(
    origin: (i32, i32),
    size: (i32, i32),
    work: (i32, i32, i32, i32),
    home: Option<(i32, i32)>,
) -> ((i32, i32), Option<(i32, i32)>) {
    let preferred = home.unwrap_or(origin);
    let place = |value: i32, low: i32, high: i32, extent: i32| value.clamp(low, (high - extent).max(low));
    let placed = (place(preferred.0, work.0, work.2, size.0), place(preferred.1, work.1, work.3, size.1));
    (placed, (placed != preferred).then(|| home.unwrap_or(origin)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_hit_scans_in_both_directions_and_stops_at_the_first_match() {
        assert_eq!(first_hit(950, 750, -4, |x| Some(x <= 900)), Some(898));
        assert_eq!(first_hit(-100, -50, 4, |x| Some(x >= -80)), Some(-80));
        assert_eq!(first_hit(8, 0, -4, |x| Some(x == 0)), Some(0));
        assert_eq!(first_hit(8, 8, -4, |_| Some(true)), Some(8));
        assert_eq!(first_hit(8, 0, -4, |_| Some(false)), None);
    }

    #[test]
    fn first_hit_aborts_failed_queries_and_invalid_or_unbounded_scans() {
        let mut calls = 0;
        assert_eq!(first_hit(8, 0, -4, |_| { calls += 1; if calls == 2 { None } else { Some(false) } }), None);
        assert_eq!(calls, 2);
        for (start, limit, step) in [(0, 1, 0), (0, 1, -1), (1, 0, 1)] {
            assert_eq!(first_hit(start, limit, step, |_| panic!("invalid scan must not query")), None);
        }
        calls = 0;
        assert_eq!(first_hit(0, i32::MAX, 1, |_| { calls += 1; Some(false) }), None);
        assert_eq!(calls, 256);
        assert_eq!(first_hit(i32::MIN, i32::MIN, -1, |_| Some(false)), None);
    }

    /// The cases of `Tests/Fixtures/server/fit-placement.json`, run by the Mac server's `FitPlacementTests` too: at scale 1
    /// a resizable window is placed as on the Mac.
    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/fit-placement.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let numbers = |value: &serde_json::Value| -> Vec<f64> { value.as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect() };
        let point = |value: &serde_json::Value| value.as_array().map(|_| { let v = numbers(value); (v[0] as i32, v[1] as i32) });
        let cases = fixture["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 12);
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let requested = numbers(&case["requested"]);
            let frame = numbers(&case["frame"]);
            let visible: Vec<i32> = numbers(&case["visible"]).iter().map(|v| *v as i32).collect();
            let size = resize_target((requested[0], requested[1]), 1.0, true, false, (visible[2], visible[3])).unwrap();
            let work = (visible[0], visible[1], visible[0] + visible[2], visible[1] + visible[3]);
            let (origin, home) = fit_origin((frame[0] as i32, frame[1] as i32), size, work, point(&case["home"]));
            let expected = numbers(&case["expected"]["frame"]);
            assert_eq!((origin.0, origin.1, size.0, size.1), (expected[0] as i32, expected[1] as i32, expected[2] as i32, expected[3] as i32), "{name}");
            assert_eq!(home, point(&case["expected"]["home"]), "{name}");
        }
    }

    #[test]
    fn resize_requests_stay_inside_the_screen() {
        // Portrait on a 1280 x 720 monitor: both sides are reduced, so the aspect ratio stays (I-39).
        assert_eq!(resize_target((820.0, 1077.0), 1.0, true, false, (1280, 680)), Some((517, 680)));
        assert_eq!(resize_target((2000.0, 600.0), 1.0, true, false, (1280, 680)), Some((1280, 384)));
        assert_eq!(resize_target((1180.0, 717.0), 1.5, true, false, (1920, 1080)), Some((1770, 1076)));
        // A stage that was briefly tiny does not shrink the window below the minimum.
        assert_eq!(resize_target((40.0, 10.0), 2.0, true, false, (2560, 1400)), Some((640, 480)));
    }

    #[test]
    fn a_window_is_moved_into_the_work_area_and_comes_back() {
        // mac-server's Transmit (I-39), in points: work area x 55..1920, y 31..1080.
        let work = (55, 31, 1920, 1080);
        let (placed, home) = fit_origin((1003, 424), (1180, 708), work, None);
        assert_eq!((placed, home), ((740, 372), Some((1003, 424))));
        // Giving its own size back: at the remembered place, which is then forgotten.
        assert_eq!(fit_origin(placed, (762, 468), work, home), ((1003, 424), None));
        // A window that fits where it is stays and remembers nothing.
        assert_eq!(fit_origin((100, 100), (600, 400), work, None), ((100, 100), None));
        // Moved again by another size that does not fit at home: the first home is kept.
        assert_eq!(fit_origin(placed, (1200, 720), work, home), ((720, 360), Some((1003, 424))));
    }

    #[test]
    fn fixed_and_full_screen_windows_are_left_alone() {
        assert_eq!(resize_target((820.0, 600.0), 1.0, false, false, (1280, 680)), None);
        assert_eq!(resize_target((820.0, 600.0), 1.0, true, true, (1280, 680)), None);
    }

    #[test]
    fn the_minimum_never_exceeds_the_work_area() {
        assert_eq!(resize_target((100.0, 100.0), 1.0, true, false, (300, 200)), Some((300, 200)));
    }

    #[test]
    fn moves_keep_the_size() {
        let start = Rect::new(100.0, 100.0, 800.0, 600.0);
        assert!(is_window_move(start, Rect::new(103.0, 100.0, 800.0, 600.0)));
        assert!(!is_window_move(start, Rect::new(101.0, 101.0, 800.0, 600.0)));
        assert!(!is_window_move(start, Rect::new(90.0, 100.0, 810.0, 600.0))); // resized from the left edge
    }

    #[test]
    fn converts_pixels_to_points() {
        assert_eq!(to_points(Rect::new(-1920.0, 300.0, 1200.0, 900.0), 1.5), Rect::new(-1280.0, 200.0, 800.0, 600.0));
    }
}
