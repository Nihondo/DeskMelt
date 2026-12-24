// parity: P-settings-thumbnail
/// The small pictures that stand for a choice in the settings (graphical settings, 2026-11-29): a screen, a window with its
/// title bar, an overlay in a corner, a finger. Each is a list of rectangles and ellipses on a 160 × 100 grid, with the colours
/// named by role, so that the views (`DMClientUI`, Android's Compose `Canvas`) only draw the table. The same table is
/// `dm-client-core/src/settings_thumbnail.rs` (shared fixture `Tests/Fixtures/settings-thumbnail/thumbnails.json`).
public enum SettingsThumbnail: String, CaseIterable, Sendable {
    case windowSizeFit, windowSizeKeep
    case closeStopViewing, closeOnRemote
    case titleBarMacAbove, titleBarWindowsOnly
    case borderOff, borderAccent, borderServer
    case cornerTopLeading, cornerTopTrailing, cornerBottomLeading, cornerBottomTrailing
    case statisticsCompact, statisticsDetailed
    case touchDirect, touchTrackpad
    case soundOff, soundViewedApps, soundEntireMachine
    case scopeLocal, scopeEntireScreen, scopeAlways
    case qualityStandard, qualityHigh, qualityLow
    case resolutionAutomatic, resolutionRetina, resolutionOneX
    /// The three layers of the faded-window preview: the screen, the inactive window (drawn at the chosen opacity) and the active one.
    case fadeScreen, fadeInactiveWindow, fadeActiveWindow
    /// The game pad sent as keys or as a game controller (App Controls), and the trackpad's edge scrolling (Touch).
    case sendAsKeys, sendAsController, edgeScroll
    /// Who can connect to the server: only the devices of this Mac's own Tailscale user, or the devices of other users too.
    case tailscaleOwnDevices, tailscaleOtherUsers

    public static let width = 160.0
    public static let height = 100.0

    /// What a colour means; the view picks the actual colour (and the light or dark variant).
    public enum Role: String, CaseIterable, Sendable {
        /// The screen's background.
        case screen
        /// The dark bands around a window that is smaller than the screen.
        case letterbox
        case window
        /// The Mac title bar and the Windows title bar.
        case macBar, windowsBar
        /// Lines of text, glyphs and other quiet details.
        case muted
        case outline
        case accent
        /// The colour of the server (the dot beside its name).
        case serverColor
        case closeDot, minimizeDot, zoomDot

        /// Red, green and blue (0...1) of the role in the light or the dark appearance; nil for `accent`, which is the
        /// platform's accent colour. The views draw with these (SwiftUI here, Rust's `role_rgb` for Windows and Android),
        /// and the table is written to `thumbnails.json` with the shapes.
        public func components(isDark: Bool) -> [Double]? {
            func grey(_ light: Double, _ dark: Double) -> [Double] {
                let value = isDark ? dark : light
                return [value, value, value]
            }
            switch self {
            case .screen: return grey(0.86, 0.17)
            case .letterbox: return grey(0.62, 0.07)
            case .window: return grey(0.99, 0.30)
            case .macBar: return grey(0.88, 0.40)
            case .windowsBar: return grey(0.95, 0.24)
            case .muted: return grey(0.62, 0.55)
            case .outline: return grey(0.55, 0.60)
            case .accent: return nil
            case .serverColor: return [0.20, 0.72, 0.40]
            case .closeDot: return [0.93, 0.42, 0.38]
            case .minimizeDot: return [0.96, 0.75, 0.27]
            case .zoomDot: return [0.35, 0.77, 0.34]
            }
        }
    }

    public struct Shape: Equatable, Sendable {
        public enum Kind: String, Sendable { case rect, ellipse }

        public var kind: Kind
        public var x: Double
        public var y: Double
        public var width: Double
        public var height: Double
        public var cornerRadius: Double
        public var fill: Role?
        public var stroke: Role?
        public var strokeWidth: Double
        public var isDashed: Bool
    }

    public var shapes: [Shape] {
        var shapes: [Shape] = []
        func rect(_ x: Double, _ y: Double, _ width: Double, _ height: Double, radius: Double = 0, fill: Role? = nil,
                  stroke: Role? = nil, lineWidth: Double = 1, dashed: Bool = false) {
            shapes.append(Shape(kind: .rect, x: x, y: y, width: width, height: height, cornerRadius: radius, fill: fill, stroke: stroke,
                                strokeWidth: lineWidth, isDashed: dashed))
        }
        func dot(_ cx: Double, _ cy: Double, _ radius: Double, fill: Role? = nil, stroke: Role? = nil, lineWidth: Double = 1) {
            shapes.append(Shape(kind: .ellipse, x: cx - radius, y: cy - radius, width: radius * 2, height: radius * 2, cornerRadius: 0,
                                fill: fill, stroke: stroke, strokeWidth: lineWidth, isDashed: false))
        }
        /// Two lines of text in a window, so that it reads as a window with something in it.
        func content(_ x: Double, _ y: Double, _ width: Double) {
            rect(x + 6, y + 18, width * 0.55, 3, radius: 1.5, fill: .muted)
            rect(x + 6, y + 26, width * 0.4, 3, radius: 1.5, fill: .muted)
        }
        /// A window with the Mac title bar (three dots) on top.
        func macWindow(_ x: Double, _ y: Double, _ width: Double, _ height: Double, stroke: Role = .outline, lineWidth: Double = 1) {
            rect(x, y, width, height, radius: 4, fill: .window, stroke: stroke, lineWidth: lineWidth)
            rect(x + 0.5, y + 0.5, width - 1, 10, radius: 3.5, fill: .macBar)
            dot(x + 6, y + 5.5, 2, fill: .closeDot)
            dot(x + 12, y + 5.5, 2, fill: .minimizeDot)
            dot(x + 18, y + 5.5, 2, fill: .zoomDot)
        }
        /// The Windows title bar at `y`: a line, a square and a cross at the end.
        func windowsBar(_ x: Double, _ y: Double, _ width: Double) {
            rect(x + 0.5, y, width - 1, 10, fill: .windowsBar)
            rect(x + width - 30, y + 5, 5, 1, fill: .muted)
            rect(x + width - 20, y + 3, 4, 4, stroke: .muted, lineWidth: 0.8)
            rect(x + width - 10, y + 3, 4, 4, fill: .muted)
        }
        func screen(fill: Role = .screen) {
            rect(0, 0, Self.width, Self.height, radius: 6, fill: fill, stroke: .outline)
        }

        switch self {
        case .windowSizeFit:
            screen()
            macWindow(5, 5, 150, 90)
            content(5, 5, 150)
        case .windowSizeKeep:
            screen(fill: .letterbox)
            macWindow(32, 18, 96, 64)
            content(32, 18, 96)
        case .closeStopViewing, .closeOnRemote:
            // This device on the left, the remote machine on the right.
            rect(4, 20, 68, 60, radius: 4, fill: .screen, stroke: .outline)
            rect(88, 20, 68, 60, radius: 4, fill: .screen, stroke: .outline)
            rect(75, 49, 10, 2, radius: 1, fill: .accent)
            rect(10, 28, 56, 44, radius: 3, stroke: .muted, dashed: true)
            if self == .closeStopViewing {
                macWindow(94, 28, 56, 44)
            } else {
                rect(94, 28, 56, 44, radius: 3, stroke: .muted, dashed: true)
            }
        case .titleBarMacAbove:
            screen()
            rect(20, 15, 120, 70, radius: 4, fill: .window, stroke: .outline)
            rect(20.5, 15.5, 119, 10, radius: 3.5, fill: .macBar)
            dot(26, 20.5, 2, fill: .closeDot)
            dot(32, 20.5, 2, fill: .minimizeDot)
            dot(38, 20.5, 2, fill: .zoomDot)
            windowsBar(20, 26, 120)
        case .titleBarWindowsOnly:
            screen()
            rect(20, 15, 120, 70, radius: 4, fill: .window, stroke: .outline)
            windowsBar(20, 15.5, 120)
        case .borderOff, .borderAccent, .borderServer:
            screen()
            let border: Role = self == .borderAccent ? .accent : (self == .borderServer ? .serverColor : .outline)
            macWindow(24, 16, 112, 68, stroke: border, lineWidth: self == .borderOff ? 1 : 3)
            content(24, 16, 112)
            if self == .borderServer { dot(122, 21.5, 3, fill: .serverColor) }
        case .cornerTopLeading, .cornerTopTrailing, .cornerBottomLeading, .cornerBottomTrailing:
            screen()
            rect(10, 10, 140, 80, radius: 3, fill: .window, stroke: .outline)
            let isLeading = self == .cornerTopLeading || self == .cornerBottomLeading
            let isTop = self == .cornerTopLeading || self == .cornerTopTrailing
            rect(isLeading ? 16 : 106, isTop ? 16 : 66, 38, 18, radius: 3, fill: .accent)
        case .statisticsCompact:
            screen()
            rect(10, 10, 140, 80, radius: 3, fill: .window, stroke: .outline)
            rect(16, 74, 36, 10, radius: 3, fill: .accent)
        case .statisticsDetailed:
            screen()
            rect(10, 10, 140, 80, radius: 3, fill: .window, stroke: .outline)
            rect(16, 50, 56, 34, radius: 3, fill: .accent)
        case .touchDirect:
            screen()
            macWindow(14, 10, 132, 80)
            content(14, 10, 132)
            dot(100, 56, 12, stroke: .accent, lineWidth: 2)
            dot(100, 56, 6, fill: .accent)
        case .touchTrackpad:
            rect(20, 4, 120, 56, radius: 4, fill: .screen, stroke: .outline)
            dot(110, 30, 4, fill: .muted)
            rect(50, 68, 60, 28, radius: 5, fill: .window, stroke: .outline)
            dot(80, 82, 6, fill: .accent)
        case .scopeLocal, .scopeEntireScreen, .scopeAlways:
            // Two screens that show a remote window: in a window (left) and as an entire screen (right). A strip at the bottom is
            // this machine (the Dock); the accent dot is where the shortcut goes.
            let goesToRemoteInWindow = self == .scopeAlways
            let goesToRemoteInEntireScreen = self != .scopeLocal
            for (originX, isEntireScreen) in [(4.0, false), (88.0, true)] {
                rect(originX, 14, 68, 72, radius: 4, fill: .screen, stroke: .outline)
                rect(originX + 1, 77, 66, 8, radius: 2, fill: .muted)
                if isEntireScreen {
                    rect(originX + 2, 16, 64, 59, radius: 2, fill: .window)
                } else {
                    macWindow(originX + 10, 24, 48, 36)
                }
                let isRemote = isEntireScreen ? goesToRemoteInEntireScreen : goesToRemoteInWindow
                dot(originX + 34, isRemote ? (isEntireScreen ? 48 : 46) : 81, 4, fill: .accent)
            }
        case .qualityStandard, .qualityHigh, .qualityLow:
            // The same window drawn with more or less detail: many thin lines (High), a few (Standard), coarse blocks (Low).
            screen()
            macWindow(20, 10, 120, 80)
            switch self {
            case .qualityHigh:
                for line in 0..<6 {
                    rect(30, 28 + Double(line) * 10, line % 2 == 0 ? 96 : 70, 2, radius: 1, fill: .muted)
                }
                dot(116, 78, 4, fill: .accent)
            case .qualityStandard:
                for line in 0..<4 {
                    rect(30, 30 + Double(line) * 14, line % 2 == 0 ? 90 : 62, 4, radius: 2, fill: .muted)
                }
                dot(116, 78, 5, fill: .accent)
            default:
                for row in 0..<3 {
                    for column in 0..<5 {
                        rect(30 + Double(column) * 20, 28 + Double(row) * 19, 18, 17, fill: (row + column) % 2 == 0 ? .muted : .outline)
                    }
                }
                rect(106, 66, 20, 18, fill: .accent)
            }
        case .resolutionAutomatic, .resolutionRetina, .resolutionOneX:
            // The window's pixels: fine (Retina), coarse (1x) or one half of each (Automatic: Retina on Apple silicon, 1x on Intel).
            screen()
            macWindow(20, 10, 120, 80)
            func fine(_ x: Double, _ width: Double) {
                for line in 0..<5 { rect(x, 30 + Double(line) * 11, width - Double(line % 2) * 18, 2, radius: 1, fill: .muted) }
            }
            func coarse(_ x: Double, _ width: Double) {
                let columns = Int(width / 14)
                for row in 0..<3 {
                    for column in 0..<columns {
                        rect(x + Double(column) * 14, 30 + Double(row) * 18, 12, 16, fill: (row + column) % 2 == 0 ? .muted : .outline)
                    }
                }
            }
            switch self {
            case .resolutionRetina: fine(30, 100)
            case .resolutionOneX: coarse(30, 100)
            default:
                fine(30, 48)
                coarse(84, 56)
                rect(79.5, 26, 1, 56, fill: .accent)
            }
        case .tailscaleOwnDevices, .tailscaleOtherUsers:
            // The server in the middle; the devices of its own user are on the left (accent, they may connect), those of another user
            // on the right (they may only when the setting is on, otherwise they are crossed out by a dashed outline).
            screen()
            rect(62, 22, 36, 56, radius: 5, fill: .window, stroke: .outline)
            rect(70, 78, 20, 5, radius: 2, fill: .muted)
            for y in [20.0, 41.0, 62.0] {
                rect(14, y, 26, 18, radius: 3, fill: .accent)
                rect(40, y + 8.5, 22, 1.5, fill: .accent)
            }
            let isAllowed = self == .tailscaleOtherUsers
            for y in [24.0, 56.0] {
                if isAllowed {
                    rect(120, y, 26, 18, radius: 3, fill: .serverColor)
                    rect(98, y + 8.5, 22, 1.5, fill: .serverColor)
                } else {
                    rect(120, y, 26, 18, radius: 3, stroke: .muted, dashed: true)
                }
            }
        case .sendAsKeys:
            screen()
            // Arrow keys and two letter keys: the pad's buttons become keys.
            for (x, y) in [(52.0, 20.0), (30.0, 46.0), (52.0, 46.0), (74.0, 46.0), (108.0, 46.0), (130.0, 46.0)] where x + 20 <= 160 {
                rect(x, y, 20, 20, radius: 4, fill: .window, stroke: .outline)
            }
            rect(52, 72, 98, 12, radius: 3, fill: .window, stroke: .outline)
        case .sendAsController:
            screen()
            rect(22, 24, 116, 56, radius: 24, fill: .window, stroke: .outline)
            rect(42, 46, 26, 9, radius: 2, fill: .muted)
            rect(50.5, 37.5, 9, 26, radius: 2, fill: .muted)
            dot(112, 40, 5.5, fill: .muted)
            dot(125, 52, 5.5, fill: .accent)
            dot(112, 64, 5.5, fill: .muted)
            dot(99, 52, 5.5, fill: .muted)
        case .edgeScroll:
            screen()
            macWindow(14, 8, 132, 84)
            content(14, 8, 132)
            // The cursor in a band along the bottom edge, and the window scrolling up.
            rect(14, 78, 132, 12, radius: 3, stroke: .accent, dashed: true)
            dot(80, 84, 4, fill: .accent)
            rect(68, 38, 24, 4, radius: 2, fill: .accent)
            rect(72, 46, 16, 4, radius: 2, fill: .accent)
            rect(76, 54, 8, 4, radius: 2, fill: .accent)
        case .fadeScreen:
            screen()
        case .fadeInactiveWindow:
            macWindow(12, 12, 100, 70)
            content(12, 12, 100)
        case .fadeActiveWindow:
            macWindow(52, 30, 100, 62)
            content(52, 30, 100)
        case .soundOff, .soundViewedApps, .soundEntireMachine:
            screen()
            let frames: [(Double, Double)] = [(8, 8), (84, 8), (8, 54), (84, 54)]
            for (index, frame) in frames.enumerated() {
                // Open windows are solid; the other windows of the machine are dashed.
                let isOpen = index < 2
                if isOpen {
                    rect(frame.0, frame.1, 68, 38, radius: 3, fill: .window, stroke: .outline)
                } else {
                    rect(frame.0, frame.1, 68, 38, radius: 3, stroke: .muted, dashed: true)
                }
                let isHeard = self == .soundEntireMachine || (self == .soundViewedApps && isOpen)
                if isHeard {
                    dot(frame.0 + 58, frame.1 + 10, 4, fill: .accent)
                    dot(frame.0 + 58, frame.1 + 10, 7, stroke: .accent)
                }
            }
        }
        return shapes
    }
}
