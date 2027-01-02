import AppKit
import DMInput

/// The server's pointer over the video while another client moves it with "Headless Mode" (G-118): the picture itself never
/// has it, and this Mac's own pointer is somewhere else. A layer takes no clicks.
@MainActor
final class RemotePointerLayer: CALayer {
    /// Where the pointer is on the window's picture; nil hides it.
    var pointer: NormalizedPoint?
    /// The server's cursor, an arrow until it has sent one.
    var cursor: NSCursor? {
        didSet { contents = nil }
    }

    override init() {
        super.init()
        anchorPoint = .zero
        isHidden = true
    }

    /// Core Animation's copy for its presentation layer.
    override nonisolated init(layer: Any) { super.init(layer: layer) }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    /// Puts the cursor's hot spot at the pointer. `video` is where the picture is in the superlayer (origin at the bottom) and
    /// `windowSize` the remote window's size in points: the cursor is as large beside the picture as it is on the server.
    func place(in video: CGRect, windowSize: CGSize, contentsScale scale: CGFloat) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        guard let pointer, video.width > 0, video.height > 0, windowSize.width > 0 else {
            isHidden = true
            return
        }
        let cursor = cursor ?? .arrow
        if contents == nil || contentsScale != scale {
            contentsScale = scale
            contents = cursor.image.layerContents(forContentsScale: scale)
        }
        let shown = video.width / windowSize.width
        let size = CGSize(width: cursor.image.size.width * shown, height: cursor.image.size.height * shown)
        frame = CGRect(x: video.minX + pointer.x * video.width - cursor.hotSpot.x * shown,
                       y: video.maxY - pointer.y * video.height + cursor.hotSpot.y * shown - size.height,
                       width: size.width, height: size.height)
        isHidden = false
    }
}
