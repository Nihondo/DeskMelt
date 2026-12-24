//! The width of the main window's sidebar on the desktop clients: the Mac client's
//! `navigationSplitViewColumnWidth(min: 200, ideal: 230, max: 320)`, which the user drags, and the fold into a rail that
//! holds only the button to open it again. The Windows client keeps it between launches as one line of text.

pub const DEFAULT_WIDTH: f32 = 230.0;
pub const MIN_WIDTH: f32 = 200.0;
pub const MAX_WIDTH: f32 = 320.0;
/// What the sidebar takes while it is folded.
pub const RAIL_WIDTH: f32 = 48.0;

/// How wide the sidebar is when it is open (what the user dragged it to), and whether it is folded.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SidebarLayout {
    pub width: f32,
    pub is_folded: bool,
}

impl Default for SidebarLayout {
    fn default() -> Self {
        Self { width: DEFAULT_WIDTH, is_folded: false }
    }
}

impl SidebarLayout {
    /// `width` kept between the least and the most; a number that is not one gives the ideal width.
    pub fn clamped(width: f32) -> f32 {
        if width.is_finite() { width.clamp(MIN_WIDTH, MAX_WIDTH) } else { DEFAULT_WIDTH }
    }

    /// The width the sidebar takes now.
    pub fn effective(self) -> f32 {
        if self.is_folded { RAIL_WIDTH } else { self.width }
    }

    /// `"230"` or `"230 folded"`.
    pub fn encode(self) -> String {
        format!("{}{}", self.width.round() as i32, if self.is_folded { " folded" } else { "" })
    }

    /// The inverse of `encode`; anything unreadable is the default.
    pub fn decode(text: &str) -> Self {
        let mut words = text.split_whitespace();
        let width = words.next().and_then(|word| word.parse::<f32>().ok()).map_or(DEFAULT_WIDTH, Self::clamped);
        Self { width, is_folded: words.next() == Some("folded") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_stays_between_the_least_and_the_most() {
        assert_eq!(SidebarLayout::clamped(100.0), MIN_WIDTH);
        assert_eq!(SidebarLayout::clamped(250.0), 250.0);
        assert_eq!(SidebarLayout::clamped(900.0), MAX_WIDTH);
        assert_eq!(SidebarLayout::clamped(f32::NAN), DEFAULT_WIDTH);
    }

    #[test]
    fn a_folded_sidebar_takes_only_the_rail() {
        let open = SidebarLayout { width: 260.0, is_folded: false };
        assert_eq!(open.effective(), 260.0);
        assert_eq!(SidebarLayout { is_folded: true, ..open }.effective(), RAIL_WIDTH);
    }

    #[test]
    fn the_saved_line_round_trips_and_bad_lines_give_the_default() {
        for layout in [SidebarLayout::default(), SidebarLayout { width: 281.0, is_folded: true }] {
            assert_eq!(SidebarLayout::decode(&layout.encode()), layout);
        }
        assert_eq!(SidebarLayout::decode("500"), SidebarLayout { width: MAX_WIDTH, is_folded: false });
        assert_eq!(SidebarLayout::decode(""), SidebarLayout::default());
        assert_eq!(SidebarLayout::decode("wide folded"), SidebarLayout { width: DEFAULT_WIDTH, is_folded: true });
    }
}
