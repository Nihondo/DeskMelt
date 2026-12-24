// parity: P-gamepad-locator
/// A small game controller with one control lit, for the rows of a game controller profile (graphical settings, 2026-11-29): "Left
/// Stick Up" or "View" says little, the picture shows where it is. Shapes on the 160 × 100 grid of `SettingsThumbnail`, drawn by
/// the same views; the table is shared with Rust (`Tests/Fixtures/gamepad-locator/locators.json`, read by `dm-client-core`).
public enum GamepadLocator {
    /// The controller: its body, then every control quietly, then `control` (when there is one) in the accent colour with a ring
    /// around it.
    public static func shapes(highlighting control: GamepadControl?) -> [SettingsThumbnail.Shape] {
        var shapes: [SettingsThumbnail.Shape] = []
        func rect(_ x: Double, _ y: Double, _ width: Double, _ height: Double, radius: Double = 0, isLit: Bool = false) {
            if isLit {
                shapes.append(.init(kind: .rect, x: x - 2, y: y - 2, width: width + 4, height: height + 4, cornerRadius: radius + 2, fill: nil,
                                    stroke: .accent, strokeWidth: 1.5, isDashed: false))
            }
            shapes.append(.init(kind: .rect, x: x, y: y, width: width, height: height, cornerRadius: radius, fill: isLit ? .accent : .muted,
                                stroke: nil, strokeWidth: 1, isDashed: false))
        }
        func dot(_ cx: Double, _ cy: Double, _ radius: Double, isLit: Bool = false) {
            if isLit {
                shapes.append(.init(kind: .ellipse, x: cx - radius - 2, y: cy - radius - 2, width: radius * 2 + 4, height: radius * 2 + 4,
                                    cornerRadius: 0, fill: nil, stroke: .accent, strokeWidth: 1.5, isDashed: false))
            }
            shapes.append(.init(kind: .ellipse, x: cx - radius, y: cy - radius, width: radius * 2, height: radius * 2, cornerRadius: 0,
                                fill: isLit ? .accent : .muted, stroke: nil, strokeWidth: 1, isDashed: false))
        }
        shapes.append(.init(kind: .rect, x: 4, y: 20, width: 152, height: 72, cornerRadius: 32, fill: .window, stroke: .outline,
                            strokeWidth: 1.5, isDashed: false))
        func lit(_ other: GamepadControl) -> Bool { other == control }

        rect(20, 3, 28, 7, radius: 3, isLit: lit(.leftTrigger))
        rect(112, 3, 28, 7, radius: 3, isLit: lit(.rightTrigger))
        rect(14, 13, 40, 8, radius: 4, isLit: lit(.leftShoulder))
        rect(106, 13, 40, 8, radius: 4, isLit: lit(.rightShoulder))
        rect(66, 34, 12, 7, radius: 3, isLit: lit(.back))
        rect(82, 34, 12, 7, radius: 3, isLit: lit(.start))
        // Left stick (upper left): the press in the middle, the four directions around it.
        rect(36, 25, 8, 7, radius: 2, isLit: lit(.leftStickUp))
        rect(36, 52, 8, 7, radius: 2, isLit: lit(.leftStickDown))
        rect(23, 38, 8, 8, radius: 2, isLit: lit(.leftStickLeft))
        rect(49, 38, 8, 8, radius: 2, isLit: lit(.leftStickRight))
        dot(40, 42, 5, isLit: lit(.leftStickButton))
        // D-pad (lower left).
        rect(47, 53, 10, 10, radius: 2, isLit: lit(.dpadUp))
        rect(47, 73, 10, 10, radius: 2, isLit: lit(.dpadDown))
        rect(37, 63, 10, 10, radius: 2, isLit: lit(.dpadLeft))
        rect(57, 63, 10, 10, radius: 2, isLit: lit(.dpadRight))
        // Face buttons (upper right): Y on top, A below, X left, B right.
        dot(122, 31, 5, isLit: lit(.y))
        dot(122, 53, 5, isLit: lit(.a))
        dot(111, 42, 5, isLit: lit(.x))
        dot(133, 42, 5, isLit: lit(.b))
        // Right stick (lower right).
        rect(106, 55, 8, 7, radius: 2, isLit: lit(.rightStickUp))
        rect(106, 78, 8, 7, radius: 2, isLit: lit(.rightStickDown))
        rect(93, 64, 8, 8, radius: 2, isLit: lit(.rightStickLeft))
        rect(119, 64, 8, 8, radius: 2, isLit: lit(.rightStickRight))
        dot(110, 68, 5, isLit: lit(.rightStickButton))
        return shapes
    }

    /// How far (in grid units) from a control a touch still counts as on it: the stick directions are small.
    public static let touchTolerance = 6.0

    /// The control a touch at (`x`, `y`) on the grid of `SettingsThumbnail` picks: the one it is on, or else the nearest within
    /// `touchTolerance`; nil away from them all.
    public static func control(atX x: Double, y: Double) -> GamepadControl? {
        var best: (control: GamepadControl, distance: Double)?
        for control in GamepadControl.allCases {
            guard let shape = shapes(highlighting: control).first(where: { $0.fill == .accent }) else { continue }
            let dx = max(shape.x - x, 0, x - (shape.x + shape.width))
            let dy = max(shape.y - y, 0, y - (shape.y + shape.height))
            let distance = (dx * dx + dy * dy).squareRoot()
            if distance <= touchTolerance, best.map({ distance < $0.distance }) ?? true { best = (control, distance) }
        }
        return best?.control
    }
}
