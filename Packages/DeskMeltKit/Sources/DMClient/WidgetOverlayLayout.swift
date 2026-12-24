import CoreGraphics
import Foundation

// parity: P-widget-overlay-layout
/// Where the widget tiles go over the stage or in the panel (G-102): left to right in the chosen order, wrapping into
/// rows, the block centred. Tiles keep their proportions; when the rows do not fit, every tile shrinks by the same scale
/// (in steps of 0.05, down to `minimumScale`), and below that the content scrolls vertically. A tile wider than the space
/// shrinks to its width whatever the minimum.
public struct WidgetOverlayLayout: Equatable, Sendable {
    public static let margin = 20.0
    public static let spacing = 12.0
    public static let minimumScale = 0.5
    /// The widget's own rounded corner, in its points (Phase 0b: about 27; a little more hides the transparent corners,
    /// which arrive black in the JPEG).
    public static let cornerRadius = 30.0

    /// Each tile's frame, in the order of the sizes given.
    public var frames: [CGRect]
    public var scale: Double
    /// The size of the whole content: the available size, or taller when it scrolls.
    public var contentSize: CGSize
    public var cornerRadius: Double

    public static func make(sizes: [CGSize], in available: CGSize) -> WidgetOverlayLayout {
        let width = max(0, Double(available.width) - 2 * margin)
        let height = max(0, Double(available.height) - 2 * margin)
        guard !sizes.isEmpty else {
            return WidgetOverlayLayout(frames: [], scale: 1, contentSize: available, cornerRadius: cornerRadius)
        }
        let widest = sizes.map { Double($0.width) }.max() ?? 0
        let top = widest > width && widest > 0 ? width / widest : 1
        var candidates = [top]
        var step = Int((top / 0.05).rounded(.down))
        while Double(step) * 0.05 >= minimumScale - 1e-9 {
            let scale = Double(step) * 0.05
            if scale < top - 1e-9 { candidates.append(scale) }
            step -= 1
        }
        var chosen = flow(sizes, scale: candidates[candidates.count - 1], width: width)
        for scale in candidates {
            let placed = flow(sizes, scale: scale, width: width)
            if placed.height <= height + 1e-9 {
                chosen = placed
                break
            }
        }
        let left = margin + (width - chosen.width) / 2
        let fits = chosen.height <= height + 1e-9
        let topEdge = fits ? margin + (height - chosen.height) / 2 : margin
        let frames = chosen.frames.map { $0.offsetBy(dx: left, dy: topEdge) }
        let contentHeight = fits ? Double(available.height) : chosen.height + 2 * margin
        return WidgetOverlayLayout(frames: frames, scale: chosen.scale,
                                   contentSize: CGSize(width: available.width, height: contentHeight),
                                   cornerRadius: cornerRadius * chosen.scale)
    }

    private struct Flow {
        var frames: [CGRect]
        var scale: Double
        var width: Double
        var height: Double
    }

    private static func flow(_ sizes: [CGSize], scale: Double, width: Double) -> Flow {
        var frames: [CGRect] = []
        var x = 0.0, y = 0.0, rowHeight = 0.0, widest = 0.0
        for size in sizes {
            let w = Double(size.width) * scale, h = Double(size.height) * scale
            if x > 0 && x + w > width + 1e-9 {
                y += rowHeight + spacing
                x = 0
                rowHeight = 0
            }
            frames.append(CGRect(x: x, y: y, width: w, height: h))
            widest = max(widest, x + w)
            x += w + spacing
            rowHeight = max(rowHeight, h)
        }
        return Flow(frames: frames, scale: scale, width: widest, height: y + rowHeight)
    }
}
