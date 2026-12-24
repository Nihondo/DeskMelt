//! Keyboard navigation for the main list's custom drawing. Targets are identities, never indices into a stale catalog.
//! Each list is one Tab stop; arrows move inside it. Native controls and buttons each have their own group.

/// A target's uncut drawing rectangle, including targets that are currently outside the viewport.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// A currently enabled target, in Tab order. Items of a group must be contiguous and in display order.
#[derive(Clone, Debug)]
pub struct Item<T> {
    pub target: T,
    pub group: u16,
    pub bounds: Bounds,
}

/// Movement inside one list. Horizontal moves stay in the same row; vertical moves prefer the nearest column.
#[derive(Clone, Copy)]
pub enum Direction { Left, Right, Up, Down, First, Last }

/// The first target of the next/previous group, wrapping at either end. A missing current target starts at an end.
pub fn tab<'a, T: PartialEq>(items: &'a [Item<T>], current: Option<&T>, backwards: bool) -> Option<&'a T> {
    let current = current.and_then(|target| items.iter().position(|item| &item.target == target));
    let item = match current {
        Some(index) if backwards => {
            let group = items[index].group;
            items[..index].iter().rposition(|item| item.group != group).map(|i| &items[i]).or_else(|| items.last())?
        }
        Some(index) => {
            let group = items[index].group;
            items[index + 1..].iter().find(|item| item.group != group).or_else(|| items.first())?
        }
        None => if backwards { items.last()? } else { items.first()? },
    };
    // A group has a single entry point regardless of the direction used to reach it.
    items.iter().find(|first| first.group == item.group).map(|first| &first.target)
}

/// Move within the current group. A removed identity has no substitute; an explicit move from no focus starts at
/// the first target. At a list boundary the current identity is retained.
pub fn arrow<'a, T: PartialEq>(items: &'a [Item<T>], current: Option<&T>, direction: Direction) -> Option<&'a T> {
    let Some(target) = current else { return items.first().map(|item| &item.target) };
    let current = items.iter().find(|item| &item.target == target)?;
    let group = || items.iter().filter(|item| item.group == current.group);
    match direction {
        Direction::First => return group().next().map(|item| &item.target),
        Direction::Last => return group().last().map(|item| &item.target),
        _ => {}
    }
    let a = current.bounds;
    let (ax, ay) = (a.x + a.width / 2.0, a.y + a.height / 2.0);
    let horizontal = matches!(direction, Direction::Left | Direction::Right);
    let candidate = group().filter_map(|item| {
        let b = item.bounds;
        let (dx, dy) = (b.x + b.width / 2.0 - ax, b.y + b.height / 2.0 - ay);
        let ahead = match direction {
            Direction::Left => dx < -0.5 && b.y < a.y + a.height && b.y + b.height > a.y,
            Direction::Right => dx > 0.5 && b.y < a.y + a.height && b.y + b.height > a.y,
            Direction::Up => dy < -0.5,
            Direction::Down => dy > 0.5,
            _ => false,
        };
        ahead.then_some((item, if horizontal { (dx.abs(), dy.abs()) } else { (dy.abs(), dx.abs()) }))
    }).min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    Some(&candidate.map_or(current, |(item, _)| item).target)
}

/// Scroll just enough to show an item. Inputs use its current drawing coordinates; oversized items align their start
/// with the viewport. The resulting offset always stays within the content's scroll range.
pub fn reveal(offset: f32, start: f32, extent: f32, viewport_start: f32, viewport_extent: f32, maximum: f32) -> f32 {
    let delta = if start < viewport_start || extent > viewport_extent {
        start - viewport_start
    } else {
        (start + extent - viewport_start - viewport_extent).max(0.0)
    };
    (offset + delta).clamp(0.0, maximum.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u32, group: u16, x: f32, y: f32) -> Item<u32> {
        Item { target: id, group, bounds: Bounds { x, y, width: 80.0, height: 60.0 } }
    }

    #[test]
    fn tab_visits_each_group_once_in_both_directions_and_wraps() {
        let items = [item(1, 0, 0.0, 0.0), item(2, 0, 0.0, 70.0), item(3, 1, 0.0, 0.0), item(4, 3, 0.0, 0.0), item(5, 3, 90.0, 0.0)];
        assert_eq!(tab(&items, None, false), Some(&1));
        assert_eq!(tab(&items, Some(&2), false), Some(&3));
        assert_eq!(tab(&items, Some(&3), false), Some(&4));
        assert_eq!(tab(&items, Some(&5), false), Some(&1));
        assert_eq!(tab(&items, Some(&4), true), Some(&3));
        assert_eq!(tab(&items, Some(&3), true), Some(&1));
        assert_eq!(tab(&items, Some(&1), true), Some(&4));
        assert_eq!(tab(&items, None, true), Some(&4));
    }

    #[test]
    fn empty_single_and_removed_targets_have_no_stale_activation_or_group_assumptions() {
        assert_eq!(tab::<u32>(&[], Some(&1), false), None);
        assert_eq!(arrow::<u32>(&[], None, Direction::Down), None);
        let items = [item(7, 5, 0.0, 0.0)];
        assert_eq!(tab(&items, Some(&7), true), Some(&7));
        assert_eq!(tab(&items, Some(&99), false), Some(&7));
        assert_eq!(arrow(&items, Some(&99), Direction::Down), None);
        assert_eq!(arrow(&items, Some(&7), Direction::Down), Some(&7));
        assert_eq!(arrow(&items, None, Direction::Down), Some(&7));
    }

    #[test]
    fn horizontal_arrows_stay_on_the_same_row_and_in_the_same_group() {
        let items = [item(1, 0, 0.0, 0.0), item(2, 0, 90.0, 0.0), item(3, 0, 0.0, 70.0), item(4, 1, 180.0, 0.0)];
        assert_eq!(arrow(&items, Some(&1), Direction::Right), Some(&2));
        assert_eq!(arrow(&items, Some(&2), Direction::Right), Some(&2));
        assert_eq!(arrow(&items, Some(&3), Direction::Right), Some(&3));
        assert_eq!(arrow(&items, Some(&2), Direction::Left), Some(&1));
        assert_eq!(arrow(&items, Some(&1), Direction::Left), Some(&1));
    }

    #[test]
    fn vertical_arrows_follow_columns_and_the_last_incomplete_grid_row() {
        let items = [item(1, 2, 0.0, 0.0), item(2, 2, 90.0, 0.0), item(3, 2, 180.0, 0.0),
            item(4, 2, 0.0, 70.0), item(5, 2, 90.0, 70.0)];
        assert_eq!(arrow(&items, Some(&1), Direction::Down), Some(&4));
        assert_eq!(arrow(&items, Some(&2), Direction::Down), Some(&5));
        assert_eq!(arrow(&items, Some(&3), Direction::Down), Some(&5));
        assert_eq!(arrow(&items, Some(&5), Direction::Up), Some(&2));
        assert_eq!(arrow(&items, Some(&5), Direction::Down), Some(&5));
        assert_eq!(arrow(&items, Some(&3), Direction::Up), Some(&3));
    }

    #[test]
    fn home_end_and_reordered_catalogs_follow_identity_instead_of_an_old_index() {
        let items = [item(9, 0, 0.0, 0.0), item(3, 0, 0.0, 70.0), item(1, 0, 0.0, 140.0), item(99, 1, 0.0, 0.0)];
        assert_eq!(arrow(&items, Some(&3), Direction::First), Some(&9));
        assert_eq!(arrow(&items, Some(&3), Direction::Last), Some(&1));
        let reordered = [item(1, 0, 0.0, 0.0), item(9, 0, 0.0, 70.0), item(3, 0, 0.0, 140.0)];
        assert_eq!(arrow(&reordered, Some(&3), Direction::Up), Some(&9));
        assert_eq!(arrow(&reordered[..2], Some(&3), Direction::Up), None);
    }

    #[test]
    fn reveal_scrolls_in_both_directions_without_moving_visible_items() {
        assert_eq!(reveal(100.0, 70.0, 20.0, 52.0, 200.0, 500.0), 100.0);
        assert_eq!(reveal(100.0, 32.0, 20.0, 52.0, 200.0, 500.0), 80.0);
        assert_eq!(reveal(100.0, 242.0, 40.0, 52.0, 200.0, 500.0), 130.0);
        assert_eq!(reveal(0.0, -500.0, 20.0, 0.0, 200.0, 500.0), 0.0);
        assert_eq!(reveal(100.0, 900.0, 20.0, 0.0, 200.0, 500.0), 500.0);
    }

    #[test]
    fn oversized_items_align_once_and_short_content_never_scrolls_negative() {
        assert_eq!(reveal(100.0, 80.0, 300.0, 52.0, 200.0, 500.0), 128.0);
        assert_eq!(reveal(128.0, 52.0, 300.0, 52.0, 200.0, 500.0), 128.0);
        assert_eq!(reveal(100.0, 900.0, 20.0, 0.0, 200.0, -20.0), 0.0);
    }
}
