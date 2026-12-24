//! Where the widget tiles go over the stage or in the panel (G-102), `DMClient/WidgetOverlayLayout.swift`.

use dm_protocol::{Point, Rect, Size};

pub const MARGIN: f64 = 20.0;
pub const SPACING: f64 = 12.0;
pub const MINIMUM_SCALE: f64 = 0.5;
/// The widget's own rounded corner in its points (about 27 measured; a little more hides the corners that arrive black).
pub const CORNER_RADIUS: f64 = 30.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// Each tile's frame, in the order of the sizes given.
    pub frames: Vec<Rect>,
    pub scale: f64,
    /// The available size, or taller when the content scrolls.
    pub content_size: Size,
    pub corner_radius: f64,
}

struct Flow {
    frames: Vec<Rect>,
    scale: f64,
    width: f64,
    height: f64,
}

// parity: P-widget-overlay-layout
/// Left to right in the given order, wrapping into rows, the block centred; tiles keep their proportions and shrink
/// together in steps of 0.05 down to `MINIMUM_SCALE` when the rows do not fit, then the content scrolls. A tile wider
/// than the space shrinks to its width whatever the minimum.
pub fn make(sizes: &[Size], available: Size) -> Layout {
    let width = (available.width - 2.0 * MARGIN).max(0.0);
    let height = (available.height - 2.0 * MARGIN).max(0.0);
    if sizes.is_empty() {
        return Layout { frames: Vec::new(), scale: 1.0, content_size: available, corner_radius: CORNER_RADIUS };
    }
    let widest = sizes.iter().map(|s| s.width).fold(0.0, f64::max);
    let top = if widest > width && widest > 0.0 { width / widest } else { 1.0 };
    let mut candidates = vec![top];
    let mut step = (top / 0.05).floor() as i64;
    while step as f64 * 0.05 >= MINIMUM_SCALE - 1e-9 {
        let scale = step as f64 * 0.05;
        if scale < top - 1e-9 {
            candidates.push(scale);
        }
        step -= 1;
    }
    let mut chosen = flow(sizes, candidates[candidates.len() - 1], width);
    for &scale in &candidates {
        let placed = flow(sizes, scale, width);
        if placed.height <= height + 1e-9 {
            chosen = placed;
            break;
        }
    }
    let left = MARGIN + (width - chosen.width) / 2.0;
    let fits = chosen.height <= height + 1e-9;
    let top_edge = if fits { MARGIN + (height - chosen.height) / 2.0 } else { MARGIN };
    let frames = chosen
        .frames
        .iter()
        .map(|f| Rect { origin: Point { x: f.origin.x + left, y: f.origin.y + top_edge }, size: f.size })
        .collect();
    let content_height = if fits { available.height } else { chosen.height + 2.0 * MARGIN };
    Layout {
        frames,
        scale: chosen.scale,
        content_size: Size { width: available.width, height: content_height },
        corner_radius: CORNER_RADIUS * chosen.scale,
    }
}

fn flow(sizes: &[Size], scale: f64, width: f64) -> Flow {
    let mut frames = Vec::with_capacity(sizes.len());
    let (mut x, mut y, mut row_height, mut widest) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    for size in sizes {
        let (w, h) = (size.width * scale, size.height * scale);
        if x > 0.0 && x + w > width + 1e-9 {
            y += row_height + SPACING;
            x = 0.0;
            row_height = 0.0;
        }
        frames.push(Rect { origin: Point { x, y }, size: Size { width: w, height: h } });
        widest = widest.max(x + w);
        x += w + SPACING;
        row_height = row_height.max(h);
    }
    Flow { frames, scale, width: widest, height: y + row_height }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn size(value: &Value) -> Size {
        Size { width: value[0].as_f64().unwrap(), height: value[1].as_f64().unwrap() }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.0015
    }

    #[test]
    fn shared_cases() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/widgets/layout.json")).unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let sizes: Vec<Size> = case["sizes"].as_array().unwrap().iter().map(size).collect();
            let layout = make(&sizes, size(&case["available"]));
            let expected = &case["expected"];
            let name = &case["name"];
            assert!(close(layout.scale, expected["scale"].as_f64().unwrap()), "{name}");
            assert!(close(layout.corner_radius, expected["cornerRadius"].as_f64().unwrap()), "{name}");
            let content = size(&expected["contentSize"]);
            assert!(close(layout.content_size.width, content.width) && close(layout.content_size.height, content.height), "{name}");
            let frames = expected["frames"].as_array().unwrap();
            assert_eq!(layout.frames.len(), frames.len(), "{name}");
            for (got, want) in layout.frames.iter().zip(frames) {
                let want: Vec<f64> = want.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
                assert!(
                    close(got.origin.x, want[0]) && close(got.origin.y, want[1]) && close(got.size.width, want[2]) && close(got.size.height, want[3]),
                    "{name}: {got:?} vs {want:?}"
                );
            }
        }
    }
}
