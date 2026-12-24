//! Cache verified close-button bounds and definite absence for the same window shape.
use dm_protocol::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub width: i32,
    pub height: i32,
    pub dpi: u32,
    pub is_zoomed: bool,
    pub process_id: u32,
    pub app_process_id: u32,
    pub window_id: u32,
}

impl Shape {
    /// Descriptions come from integer capture pixels; allow division noise, not a stale one-pixel resize.
    pub fn matches_size(self, size: dm_protocol::Size) -> bool {
        let scale = f64::from(self.dpi.max(96)) / 96.0;
        (size.width * scale).round() == f64::from(self.width)
            && (size.height * scale).round() == f64::from(self.height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    Transient(&'static str),
    Definite(&'static str),
}

impl Miss {
    fn reason(self) -> &'static str {
        match self {
            Self::Transient(reason) | Self::Definite(reason) => reason,
        }
    }
}

fn reuse(miss: Miss, cached: Option<(Shape, Rect)>, now: Shape) -> Option<Rect> {
    let (shape, bounds) = cached?;
    (matches!(miss, Miss::Transient(_)) && shape == now).then_some(bounds)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Miss { reason: &'static str, kept: bool },
    Found,
}

pub(crate) struct Resolution {
    pub bounds: Option<Rect>,
    pub change: Option<Change>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Lookup {
    Found(Rect),
    Absent,
}

/// UI Automation facts, gathered without invoking or clicking the control.
#[derive(Clone, Copy)]
pub(crate) struct AutomationButton {
    pub bounds: Rect,
    pub process_id: u32,
    pub has_close_id: bool,
    pub is_titlebar_child: bool,
    pub is_rightmost: bool,
    pub is_enabled: bool,
    pub is_offscreen: bool,
    pub has_invoke: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AutomationCandidate {
    pub bounds: Rect,
    can_accept_client: bool,
}

impl AutomationCandidate {
    /// Custom Explorer captions return HTCLIENT; only a directly identified, actionable title-bar Close qualifies.
    pub fn accepts_hit(self, hit: isize) -> bool {
        hit == 20 || (hit == 1 && self.can_accept_client)
    }
}

pub(crate) fn automation_candidate(button: AutomationButton, size: dm_protocol::Size,
    process_id: u32, app_process_id: u32) -> Option<AutomationCandidate> {
    let rect = button.bounds;
    if !button.is_enabled || button.is_offscreen || button.process_id == 0
        || (button.process_id != process_id && button.process_id != app_process_id)
        || !(button.has_close_id || button.is_titlebar_child && button.is_rightmost) {
        return None;
    }
    let (x, y, width, height) = (rect.origin.x, rect.origin.y, rect.size.width, rect.size.height);
    if ![x, y, width, height, size.width, size.height].iter().all(|value| value.is_finite())
        || size.width <= 0.0 || size.height <= 0.0 || x < 0.0 || y < 0.0
        || width <= 0.0 || height <= 0.0 || width > 120.0 || height > 60.0
        || x < size.width - 240.0 || y + height > 60.0
        || x + width > size.width + 0.5 || y + height > size.height + 0.5 {
        return None;
    }
    let (width, height) = ((x + width).min(size.width)-x, (y + height).min(size.height)-y);
    if width <= 0.0 || height <= 0.0 { return None; }
    Some(AutomationCandidate { bounds: Rect::new(x, y, width, height),
        can_accept_client: button.has_close_id && button.is_titlebar_child && button.has_invoke })
}

pub(crate) struct Cache {
    verified: Vec<(usize, Shape, Rect)>,
    absent: Vec<(usize, Shape)>,
    misses: Vec<(usize, Change)>,
}

impl Cache {
    const LIMIT: usize = 64;

    pub const fn new() -> Self {
        Self { verified: Vec::new(), absent: Vec::new(), misses: Vec::new() }
    }

    /// The caller checks availability and described size before looking up relative bounds, without OS calls here.
    pub fn lookup(&self, hwnd: usize, shape: Shape) -> Option<Lookup> {
        if let Some((_, _, bounds)) = self.verified.iter().find(|entry| entry.0 == hwnd && entry.1 == shape) {
            return Some(Lookup::Found(*bounds));
        }
        self.absent.iter().any(|entry| entry.0 == hwnd && entry.1 == shape).then_some(Lookup::Absent)
    }

    /// OS calls are complete before this runs. `may_reuse` requires availability and the described size to match.
    pub fn resolve(&mut self, hwnd: usize, shape: Shape, result: Result<Rect, Miss>, may_reuse: bool) -> Resolution {
        self.absent.retain(|entry| entry.0 != hwnd);
        match result {
            Ok(bounds) => {
                let found = self.lookup(hwnd, shape) != Some(Lookup::Found(bounds));
                self.verified.retain(|entry| entry.0 != hwnd);
                self.verified.push((hwnd, shape, bounds));
                if self.verified.len() > Self::LIMIT { self.verified.remove(0); }
                let recovered = self.misses.iter().any(|entry| entry.0 == hwnd);
                self.misses.retain(|entry| entry.0 != hwnd);
                Resolution { bounds: Some(bounds), change: (found || recovered).then_some(Change::Found) }
            }
            Err(miss) => {
                // Disabled/hidden windows and stale descriptions are not evidence of a missing button.
                if may_reuse && matches!(miss, Miss::Definite(_)) {
                    self.absent.push((hwnd, shape));
                    if self.absent.len() > Self::LIMIT { self.absent.remove(0); }
                }
                let cached = self.verified.iter().find(|entry| entry.0 == hwnd).map(|entry| (entry.1, entry.2));
                let bounds = if may_reuse { reuse(miss, cached, shape) } else { None };
                // A definite miss or a changed shape must not resurrect an older rectangle on the next timeout.
                if bounds.is_none() { self.verified.retain(|entry| entry.0 != hwnd); }
                let state = Change::Miss { reason: miss.reason(), kept: bounds.is_some() };
                let changed = self.misses.iter().find(|entry| entry.0 == hwnd).map(|entry| entry.1) != Some(state);
                self.misses.retain(|entry| entry.0 != hwnd);
                self.misses.push((hwnd, state));
                if self.misses.len() > Self::LIMIT { self.misses.remove(0); }
                Resolution { bounds, change: changed.then_some(state) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape() -> Shape {
        Shape { width: 802, height: 600, dpi: 144, is_zoomed: false, process_id: 10, app_process_id: 11, window_id: 12 }
    }

    fn bounds() -> Rect { Rect::new(733.0 / 1.5, 0.0, 69.0 / 1.5, 30.0) }

    fn explorer_button() -> AutomationButton {
        AutomationButton { bounds: Rect::new(991.0, 1.0, 47.0, 30.0), process_id: 10,
            has_close_id: true, is_titlebar_child: true, is_rightmost: true,
            is_enabled: true, is_offscreen: false, has_invoke: true }
    }

    #[test]
    fn client_hits_require_an_actionable_titlebar_close_from_the_target_process() {
        let size = dm_protocol::Size::new(1038.0, 605.0);
        let button = explorer_button();
        let candidate = automation_candidate(button, size, 10, 11).unwrap();
        assert_eq!(candidate.bounds, button.bounds);
        for hit in -2..=22 { assert_eq!(candidate.accepts_hit(hit), [1, 20].contains(&hit)); }
        for changed in [AutomationButton { has_close_id: false, ..button },
            AutomationButton { is_titlebar_child: false, ..button }, AutomationButton { has_invoke: false, ..button }] {
            let candidate = automation_candidate(changed, size, 10, 11).unwrap();
            assert!(!candidate.accepts_hit(1));
            assert!(candidate.accepts_hit(20));
        }
        for changed in [AutomationButton { is_enabled: false, ..button },
            AutomationButton { is_offscreen: true, ..button }, AutomationButton { process_id: 99, ..button },
            AutomationButton { process_id: 0, ..button },
            AutomationButton { has_close_id: false, is_titlebar_child: false, ..button },
            AutomationButton { has_close_id: false, is_rightmost: false, ..button }] {
            assert!(automation_candidate(changed, size, 10, 11).is_none());
        }
    }

    #[test]
    fn automation_rejects_body_tab_and_invalid_bounds_and_clips_only_rounding_noise() {
        let size = dm_protocol::Size::new(1038.0, 605.0);
        let button = explorer_button();
        for bounds in [Rect::new(991.0, 80.0, 47.0, 30.0), Rect::new(100.0, 1.0, 47.0, 30.0),
            Rect::new(991.0, 1.0, 121.0, 30.0), Rect::new(991.0, -1.0, 47.0, 30.0),
            Rect::new(991.0, 1.0, 0.0, 30.0), Rect::new(f64::NAN, 1.0, 47.0, 30.0),
            Rect::new(991.0, 1.0, 47.6, 30.0)] {
            assert!(automation_candidate(AutomationButton { bounds, ..button }, size, 10, 11).is_none());
        }
        let candidate = automation_candidate(AutomationButton { bounds: Rect::new(991.0, 1.0, 47.5, 30.0), ..button }, size, 10, 11).unwrap();
        assert_eq!(candidate.bounds, button.bounds);
        assert!(automation_candidate(button, dm_protocol::Size::new(f64::NAN, 605.0), 10, 11).is_none());
    }

    #[test]
    fn transient_misses_reuse_only_the_same_shape() {
        let saved = shape();
        let transient = Miss::Transient("timeout");
        assert_eq!(reuse(transient, Some((saved, bounds())), saved), Some(bounds()));
        assert_eq!(reuse(transient, None, saved), None);
        assert_eq!(reuse(Miss::Definite("disabled"), Some((saved, bounds())), saved), None);
        let mut variants = [saved; 7];
        variants[0].width += 1;
        variants[1].height += 1;
        variants[2].dpi += 1;
        variants[3].is_zoomed = true;
        variants[4].process_id += 1;
        variants[5].app_process_id += 1;
        variants[6].window_id += 1;
        for now in variants { assert_eq!(reuse(transient, Some((saved, bounds())), now), None); }
    }

    #[test]
    fn described_size_must_round_back_to_the_same_capture_pixels() {
        let now = Shape { dpi: 216, ..shape() };
        let scale = 2.25;
        assert!(now.matches_size(dm_protocol::Size::new(802.0 / scale, 600.0 / scale)));
        // A one-pixel mismatch is below 0.5 DIP at this scale, but is a real resize, not division noise.
        assert!(!now.matches_size(dm_protocol::Size::new(801.0 / scale, 600.0 / scale)));
        assert!(!now.matches_size(dm_protocol::Size::new(802.0 / scale, 599.0 / scale)));
    }

    #[test]
    fn repeated_misses_are_quiet_and_recovery_is_reported_once() {
        let mut cache = Cache::new();
        assert_eq!(cache.resolve(1, shape(), Ok(bounds()), true).change, Some(Change::Found));
        let failure = Err(Miss::Transient("timeout"));
        let first = cache.resolve(1, shape(), failure, true);
        assert_eq!(first.bounds, Some(bounds()));
        assert_eq!(first.change, Some(Change::Miss { reason: "timeout", kept: true }));
        assert_eq!(cache.resolve(1, shape(), failure, true).change, None);
        assert_eq!(cache.resolve(1, shape(), Ok(bounds()), true).change, Some(Change::Found));
        assert_eq!(cache.resolve(1, shape(), Ok(bounds()), true).change, None);
    }

    #[test]
    fn definite_misses_discard_the_verified_rectangle() {
        let mut cache = Cache::new();
        cache.resolve(1, shape(), Ok(bounds()), true);
        assert_eq!(cache.resolve(1, shape(), Err(Miss::Definite("disabled")), true).bounds, None);
        assert_eq!(cache.resolve(1, shape(), Err(Miss::Transient("timeout")), true).bounds, None);
    }

    #[test]
    fn shape_or_described_size_changes_discard_the_old_rectangle() {
        for may_reuse in [false, true] {
            let mut cache = Cache::new();
            cache.resolve(1, shape(), Ok(bounds()), true);
            let changed = if may_reuse { Shape { width: 900, ..shape() } } else { shape() };
            assert_eq!(cache.resolve(1, changed, Err(Miss::Transient("frame mismatch")), may_reuse).bounds, None);
            assert_eq!(cache.resolve(1, shape(), Err(Miss::Transient("timeout")), true).bounds, None);
        }
    }

    #[test]
    fn windows_are_independent_and_both_histories_are_bounded() {
        let mut cache = Cache::new();
        for hwnd in 0..=Cache::LIMIT { cache.resolve(hwnd, shape(), Ok(bounds()), true); }
        assert_eq!(cache.verified.len(), Cache::LIMIT);
        assert_eq!(cache.resolve(0, shape(), Err(Miss::Transient("timeout")), true).bounds, None);
        assert_eq!(cache.resolve(Cache::LIMIT, shape(), Err(Miss::Transient("timeout")), true).bounds, Some(bounds()));
        for hwnd in 0..=Cache::LIMIT { cache.resolve(hwnd, shape(), Err(Miss::Definite("absent")), true); }
        assert_eq!(cache.misses.len(), Cache::LIMIT);
        assert!(cache.verified.is_empty());
    }

    #[test]
    fn changed_reasons_and_reuse_state_are_reported() {
        let mut cache = Cache::new();
        cache.resolve(1, shape(), Ok(bounds()), true);
        cache.resolve(1, shape(), Err(Miss::Transient("timeout")), true);
        assert_eq!(cache.resolve(1, shape(), Err(Miss::Transient("timeout")), false).change,
            Some(Change::Miss { reason: "timeout", kept: false }));
        assert_eq!(cache.resolve(1, shape(), Err(Miss::Definite("disabled")), true).change,
            Some(Change::Miss { reason: "disabled", kept: false }));
    }

    #[test]
    fn lookup_returns_found_and_absent_only_for_the_same_window_and_shape() {
        let mut cache = Cache::new();
        let saved = shape();
        cache.resolve(1, saved, Ok(bounds()), true);
        cache.resolve(2, saved, Err(Miss::Definite("no close hit")), true);
        assert_eq!(cache.lookup(1, saved), Some(Lookup::Found(bounds())));
        assert_eq!(cache.lookup(2, saved), Some(Lookup::Absent));
        assert_eq!(cache.lookup(3, saved), None);
        let mut variants = [saved; 7];
        variants[0].width += 1;
        variants[1].height += 1;
        variants[2].dpi += 1;
        variants[3].is_zoomed = true;
        variants[4].process_id += 1;
        variants[5].app_process_id += 1;
        variants[6].window_id += 1;
        for changed in variants {
            assert_eq!(cache.lookup(1, changed), None);
            assert_eq!(cache.lookup(2, changed), None);
        }
    }

    #[test]
    fn absence_is_bounded_and_discarded_after_success_shape_change_or_unavailability() {
        let mut cache = Cache::new();
        let absent = Err(Miss::Definite("no close hit"));
        for hwnd in 0..=Cache::LIMIT { cache.resolve(hwnd, shape(), absent, true); }
        assert_eq!(cache.absent.len(), Cache::LIMIT);
        assert_eq!(cache.lookup(0, shape()), None);
        assert_eq!(cache.lookup(Cache::LIMIT, shape()), Some(Lookup::Absent));
        cache.resolve(1, shape(), Ok(bounds()), true);
        assert_eq!(cache.lookup(1, shape()), Some(Lookup::Found(bounds())));
        let changed = Shape { width: 900, ..shape() };
        cache.resolve(2, changed, Err(Miss::Transient("timeout")), true);
        assert_eq!(cache.lookup(2, shape()), None);
        assert_eq!(cache.lookup(2, changed), None);
        cache.resolve(3, shape(), Err(Miss::Definite("window disabled")), false);
        assert_eq!(cache.lookup(3, shape()), None);
        cache.resolve(4, shape(), Err(Miss::Transient("timeout")), true);
        assert_eq!(cache.lookup(4, shape()), None);
    }
}
