import CoreGraphics

// parity: P-stage-split
/// Where a stage in two halves puts them: the remote window above, everything that is touched below. Either the screen is folded
/// in the middle (iPhone Duo half folded like a laptop) and the fold says where, or the user split the stage and drags the
/// grip between the halves. Rectangles only; the app reads the fold from the system and draws. The Rust side (Android) is
/// `dm_client_core::fold_layout`, which knows no folds; both are checked against `Tests/Fixtures/stage/stage-split.json`.
public struct FoldLayout: Equatable, Sendable {
    /// The remote window's part, above the fold.
    public var upper: CGRect
    /// The controls' part, below the fold.
    public var lower: CGRect

    public init(upper: CGRect, lower: CGRect) {
        self.upper = upper
        self.lower = lower
    }

    /// A half smaller than this is of no use (points): the stage stays in one piece.
    public static let minimumHalfHeight: CGFloat = 240

    /// The halves of a stage of `size`, or nil when it is not folded across: `folds` are the active folds in the stage's
    /// coordinates, with the room to keep clear around them. A fold that runs from top to bottom (a book) does not split it.
    public init?(size: CGSize, folds: [CGRect]) {
        let stage = CGRect(origin: .zero, size: size)
        guard let fold = folds.first(where: { $0.width > $0.height && $0.width >= size.width / 2 && $0.minY > 0 && $0.maxY < size.height })
        else { return nil }
        let upper = CGRect(x: 0, y: 0, width: stage.width, height: fold.minY)
        let lower = CGRect(x: 0, y: fold.maxY, width: stage.width, height: stage.height - fold.maxY)
        guard min(upper.height, lower.height) >= Self.minimumHalfHeight else { return nil }
        self.init(upper: upper, lower: lower)
    }

    /// A stage narrower than this has keys too small to type on: it is not split by hand.
    public static let minimumWidth: CGFloat = 600
    /// The grip between the halves of a stage without a fold.
    public static let gripHeight: CGFloat = 20
    /// The upper half's share of what the grip leaves.
    public static let shareRange: ClosedRange<CGFloat> = 0.3...0.7
    public static let defaultShare: CGFloat = 0.5

    /// Whether a stage of `size` has room for two halves.
    public static func canSplit(_ size: CGSize) -> Bool {
        size.width >= minimumWidth && size.height >= 2 * minimumHalfHeight + gripHeight
    }

    /// The share within what the setting takes; not a number is the default.
    public static func clampedShare(_ share: CGFloat) -> CGFloat {
        share.isFinite ? min(max(share, shareRange.lowerBound), shareRange.upperBound) : defaultShare
    }

    /// The share with the grip's middle at `y` in a stage of `height`.
    public static func share(gripAt y: CGFloat, height: CGFloat) -> CGFloat {
        let room = height - gripHeight
        return room > 0 ? clampedShare((y - gripHeight / 2) / room) : defaultShare
    }

    /// The halves of a stage of `size` that the user split, or nil where it has no room for them. Neither half gets lower than
    /// `minimumHalfHeight`, whatever the share.
    public init?(size: CGSize, upperShare: CGFloat) {
        guard Self.canSplit(size) else { return nil }
        let room = size.height - Self.gripHeight
        let wanted = (room * Self.clampedShare(upperShare)).rounded()
        let upper = min(max(wanted, Self.minimumHalfHeight), room - Self.minimumHalfHeight)
        self.init(upper: CGRect(x: 0, y: 0, width: size.width, height: upper),
                  lower: CGRect(x: 0, y: upper + Self.gripHeight, width: size.width, height: room - upper))
    }

    /// The inner display of an iPhone Duo in portrait, in points.
    public static let duoSize = CGSize(width: 669, height: 951)
    /// How many of its points an inch has: 1878 pixels at 430 per inch are the 669 points across.
    public static let duoPointsPerInch: CGFloat = 669 / (1878 / 430)
    /// The room kept clear at its fold (measured in the iOS 27.1 simulator; not a documented value).
    public static let duoFoldHeight: CGFloat = 40

    /// The halves of a stage of `size` that has no fold: as if there were one across its middle.
    public init?(withoutFoldIn size: CGSize) {
        self.init(size: size, folds: [CGRect(x: 0, y: (size.height - Self.duoFoldHeight) / 2, width: size.width, height: Self.duoFoldHeight)])
    }

    /// The scale that shows an iPhone Duo at its real size on a screen of `pointsPerInch`, smaller where `area` has no room for it.
    public static func duoScale(in area: CGSize, pointsPerInch: CGFloat) -> CGFloat {
        guard pointsPerInch > 0, area.width > 0, area.height > 0 else { return 1 }
        return min(pointsPerInch / duoPointsPerInch, area.width / duoSize.width, area.height / duoSize.height)
    }
}
