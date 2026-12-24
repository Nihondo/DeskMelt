//! Where the caret is from what UI Automation tells about the text around it (`win::caret`), for apps that draw
//! their own caret (browsers, Explorer's fields, XAML text boxes) and so show no system caret (M-43).

/// A rectangle in screen pixels: x, y, width, height.
pub type Bounds = (f64, f64, f64, f64);

/// The caret from the bounds of the caret range (`TextPattern2::GetCaretRange`, usually one empty-width rectangle
/// where it is), else the character after it (its left edge), else the one before it (its right edge). Rectangles
/// without height say nothing.
pub fn pick(caret: &[Bounds], next: Option<Bounds>, previous: Option<Bounds>) -> Option<Bounds> {
    let has_height = |rect: &Bounds| rect.3 > 0.0;
    if let Some(&(x, y, width, height)) = caret.iter().find(|rect| has_height(rect)) {
        return Some((x, y, width.max(1.0), height));
    }
    if let Some((x, y, _, height)) = next.filter(has_height) {
        return Some((x, y, 1.0, height));
    }
    previous.filter(has_height).map(|(x, y, width, height)| (x + width, y, 1.0, height))
}

/// A font size in typographic points (1/72 inch, UI Automation's) as the client's points (1/96 inch at 100 %, the
/// window's pixels over its scale).
pub fn font_points(typographic: f64) -> f64 {
    typographic * 96.0 / 72.0
}

/// Groups the doubles of `GetBoundingRectangles` (x, y, width, height per rectangle; a trailing partial group is
/// left out).
pub fn rectangles(values: &[f64]) -> Vec<Bounds> {
    values.as_chunks::<4>().0.iter().map(|&[x, y, width, height]| (x, y, width, height)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caret_range_wins_and_gets_a_width() {
        let caret = [(0.0, 0.0, 0.0, 0.0), (120.0, 40.0, 0.0, 18.0)];
        assert_eq!(pick(&caret, Some((10.0, 10.0, 8.0, 18.0)), None), Some((120.0, 40.0, 1.0, 18.0)));
    }

    #[test]
    fn without_a_caret_rectangle_the_next_character_tells() {
        assert_eq!(pick(&[], Some((60.0, 20.0, 8.0, 18.0)), Some((50.0, 20.0, 8.0, 18.0))), Some((60.0, 20.0, 1.0, 18.0)));
    }

    #[test]
    fn at_the_end_of_the_text_the_previous_character_tells() {
        assert_eq!(pick(&[], None, Some((50.0, 20.0, 8.0, 18.0))), Some((58.0, 20.0, 1.0, 18.0)));
        assert_eq!(pick(&[], Some((0.0, 0.0, 0.0, 0.0)), Some((50.0, 20.0, 8.0, 18.0))), Some((58.0, 20.0, 1.0, 18.0)));
    }

    #[test]
    fn nothing_with_height_is_nothing() {
        assert_eq!(pick(&[(5.0, 5.0, 0.0, 0.0)], None, None), None);
    }

    #[test]
    fn twelve_point_text_is_sixteen_client_points() {
        assert_eq!(font_points(12.0), 16.0);
    }

    #[test]
    fn rectangles_come_in_fours() {
        assert_eq!(rectangles(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]), vec![(1.0, 2.0, 3.0, 4.0), (5.0, 6.0, 7.0, 8.0)]);
    }
}
