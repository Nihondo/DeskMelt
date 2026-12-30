import CoreGraphics

/// Where a stage that is folded in the middle puts its two halves (iPhone Duo half folded like a laptop): the remote
/// window above the fold, everything that is touched below it. Also the stand-in for it on an iPad that lies flat in portrait,
/// which has no fold. Rectangles only; the app reads the fold from the system and draws.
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

/// What an iPad does while it lies flat in portrait.
public enum LaidFlatLayout: String, Sendable, CaseIterable {
    /// Nothing: the stage is the same as upright.
    case off
    /// The window above and the controls below, over the whole screen.
    case fullScreen
    /// The same as large as on an iPhone Duo, to try its keys and trackpad at their real size.
    case duoSize
}

/// Whether a tablet lies flat with its screen up, from the gravity along the axis out of its screen (-1 lying on a table, 0
/// standing up). It counts as flat up to about 20° and stops being so at about 35°, after a few readings that agree, so that a
/// tap or a moment of tilting it does not change the stage.
public struct LaidFlatDetector: Equatable, Sendable {
    public private(set) var isFlat = false
    private var agreeing = 0

    private static let flat = -0.94
    private static let raised = -0.82
    /// At five readings a second, about half a second.
    private static let readings = 3

    public init() {}

    public mutating func update(gravityZ: Double) {
        guard isFlat ? gravityZ > Self.raised : gravityZ < Self.flat else {
            agreeing = 0
            return
        }
        agreeing += 1
        guard agreeing >= Self.readings else { return }
        isFlat.toggle()
        agreeing = 0
    }
}
