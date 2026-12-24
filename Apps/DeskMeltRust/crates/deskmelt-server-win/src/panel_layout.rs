//! Where the tray panel opens (`win::tray_panel`): next to the notification-area icon, inside the monitor's work area.
//! Plain numbers, so the placement is tested on the Mac too.

/// A rectangle in screen pixels (`right` and `bottom` are exclusive, like `RECT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub fn center_x(&self) -> i32 {
        self.left + (self.right - self.left) / 2
    }

    pub fn center_y(&self) -> i32 {
        self.top + (self.bottom - self.top) / 2
    }
}

/// The top-left corner for a panel of `width` x `height` that belongs to the icon at `anchor`, inside `work` (the
/// monitor without the taskbar), leaving `gap` to the work area's edge.
///
/// The panel sits on the work-area edge nearest the icon: above a taskbar at the bottom, below one at the top, beside
/// one at the left or right. An icon inside the work area (the overflow flyout) gets the panel above or below it,
/// whichever half of the work area it is in. The other axis follows the icon and is kept inside the work area.
pub fn place(anchor: Area, width: i32, height: i32, work: Area, gap: i32) -> (i32, i32) {
    let clamp = |value: i32, low: i32, high: i32| value.min(high).max(low);
    let across = |center: i32, size: i32, low: i32, high: i32| clamp(center - size / 2, low + gap, high - size - gap);
    if anchor.center_x() < work.left {
        return (work.left + gap, across(anchor.center_y(), height, work.top, work.bottom));
    }
    if anchor.center_x() >= work.right {
        return (work.right - width - gap, across(anchor.center_y(), height, work.top, work.bottom));
    }
    let x = across(anchor.center_x(), width, work.left, work.right);
    let y = if anchor.center_y() >= work.top + (work.bottom - work.top) / 2 {
        work.bottom - height - gap
    } else {
        work.top + gap
    };
    (x, y)
}

/// The top-left corner for a popover of `width` x `height` that belongs to the button at `anchor` (the Mac's popover
/// under a button): centered below it, or above it when the work area has no room below, and kept inside `work`.
pub fn place_popover(anchor: Area, width: i32, height: i32, work: Area, gap: i32) -> (i32, i32) {
    let clamp = |value: i32, low: i32, high: i32| value.min(high).max(low);
    let x = clamp(anchor.center_x() - width / 2, work.left + gap, work.right - width - gap);
    let below = anchor.bottom + gap;
    let above = anchor.top - gap - height;
    let y = if below + height <= work.bottom - gap || above < work.top + gap { below } else { above };
    (x, clamp(y, work.top + gap, work.bottom - height - gap))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Area = Area { left: 0, top: 0, right: 1920, bottom: 1040 };
    const GAP: i32 = 12;

    fn icon(x: i32, y: i32) -> Area {
        Area { left: x, top: y, right: x + 24, bottom: y + 40 }
    }

    #[test]
    fn a_bottom_taskbar_puts_the_panel_above_the_icon() {
        // Icon at the right end of the taskbar (y is below the work area).
        let (x, y) = place(icon(1700, 1040), 340, 210, WORK, GAP);
        assert_eq!(y, 1040 - 210 - GAP);
        assert_eq!(x, 1712 - 170);
    }

    #[test]
    fn the_panel_stays_inside_the_work_area_sideways() {
        assert_eq!(place(icon(1890, 1040), 340, 210, WORK, GAP).0, 1920 - 340 - GAP);
        assert_eq!(place(icon(0, 1040), 340, 210, WORK, GAP).0, GAP);
    }

    #[test]
    fn a_top_taskbar_puts_the_panel_below_the_icon() {
        let work = Area { top: 48, ..WORK };
        assert_eq!(place(icon(1700, 0), 340, 210, work, GAP).1, 48 + GAP);
    }

    #[test]
    fn a_side_taskbar_puts_the_panel_beside_it() {
        let work = Area { left: 64, ..WORK };
        let (x, y) = place(Area { left: 8, top: 900, right: 56, bottom: 940 }, 340, 210, work, GAP);
        assert_eq!(x, 64 + GAP);
        assert_eq!(y, 920 - 105);
        let work = Area { right: 1856, ..WORK };
        let (x, y) = place(Area { left: 1864, top: 10, right: 1912, bottom: 50 }, 340, 210, work, GAP);
        assert_eq!(x, 1856 - 340 - GAP);
        assert_eq!(y, GAP);
    }

    #[test]
    fn an_icon_inside_the_work_area_picks_the_nearer_half() {
        let lower = place(Area { left: 1500, top: 700, right: 1524, bottom: 724 }, 340, 210, WORK, GAP);
        assert_eq!(lower.1, 1040 - 210 - GAP);
        let upper = place(Area { left: 1500, top: 100, right: 1524, bottom: 124 }, 340, 210, WORK, GAP);
        assert_eq!(upper.1, GAP);
    }

    #[test]
    fn a_popover_opens_below_its_button_when_there_is_room() {
        let button = Area { left: 400, top: 100, right: 440, bottom: 132 };
        assert_eq!(place_popover(button, 320, 368, WORK, 8), (420 - 160, 132 + 8));
    }

    #[test]
    fn a_popover_flips_above_a_button_near_the_bottom() {
        let button = Area { left: 1600, top: 860, right: 1632, bottom: 892 };
        assert_eq!(place_popover(button, 320, 368, WORK, 8), (1616 - 160, 860 - 8 - 368));
    }

    #[test]
    fn a_popover_stays_inside_the_work_area() {
        let button = Area { left: 1890, top: 100, right: 1920, bottom: 132 };
        assert_eq!(place_popover(button, 320, 368, WORK, 8).0, 1920 - 320 - 8);
        let tall = place_popover(button, 320, 2000, WORK, 8);
        assert_eq!(tall.1, 8);
    }

    #[test]
    fn a_monitor_that_is_not_at_the_origin() {
        let work = Area { left: 1920, top: 0, right: 3840, bottom: 1040 };
        let (x, y) = place(icon(2000, 1040), 340, 210, work, GAP);
        assert_eq!((x, y), (1920 + GAP, 1040 - 210 - GAP)); // the icon is near this monitor's left edge
        assert_eq!(place(icon(3000, 1040), 340, 210, work, GAP).0, 3012 - 170);
    }
}
