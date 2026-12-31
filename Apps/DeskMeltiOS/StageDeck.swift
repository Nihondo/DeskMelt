import DMClient
import DMClientUI
import DMInput
import DMLocalization
import SwiftUI
import UIKit

/// What is below the fold while the stage is in two halves.
enum DeckPanel: CaseIterable {
    /// Keys and a trackpad, as on a laptop.
    case keyboard
    /// The on-screen game pad, as on a handheld console.
    case gamepad
    /// This device's own keyboard, with the text bar.
    case text

    var title: String {
        switch self {
        case .keyboard: L10n.text("Keyboard and Trackpad")
        case .gamepad: L10n.text("On-Screen Game Pad")
        case .text: L10n.text("Type with This Device's Keyboard")
        }
    }

    /// The keyboard's picture is this device's keyboard, here and in the toolbar; the drawn one has a picture of its own
    /// (`KeyboardTrackpadShape`).
    var image: String {
        switch self {
        case .keyboard: "keyboard"
        case .gamepad: "gamecontroller"
        case .text: "keyboard"
        }
    }

    var identifier: String {
        switch self {
        case .keyboard: "DeckKeyboard"
        case .gamepad: "DeckGamepad"
        case .text: "DeckText"
        }
    }
}

/// The stage in two halves: its parts, in a frame of `size` points that is drawn at `scale`.
struct StageDeck: Equatable {
    /// Why the stage is in two halves, which decides what is between them and whether the user can leave them.
    enum Origin {
        /// The screen is folded there (iPhone Duo): the fold decides, and nothing is drawn on it.
        case fold
        /// The user asked for them: the grip between them moves.
        case split
        /// As `split`, at the real size of a half folded iPhone Duo (`-DMDuoSize`, tests only).
        case duoTrial
    }
    var layout: FoldLayout
    var size: CGSize
    var scale: CGFloat = 1
    var origin: Origin

    /// The halves of a stage of `area`: at its fold, or, where the user asked for them, as the grip was left.
    @MainActor
    init?(area: CGSize, folds: [CGRect], isSplit: Bool, upperShare: CGFloat) {
        if let layout = FoldLayout(size: area, folds: folds) {
            self.layout = layout
            size = area
            origin = .fold
            return
        }
        guard isSplit else { return nil }
        #if DEBUG
        if ProcessInfo.processInfo.arguments.contains("-DMDuoSize"), let layout = FoldLayout(withoutFoldIn: FoldLayout.duoSize) {
            self.layout = layout
            size = FoldLayout.duoSize
            scale = FoldLayout.duoScale(in: area, pointsPerInch: ScreenScale.current)
            origin = .duoTrial
            return
        }
        #endif
        guard let layout = FoldLayout(size: area, upperShare: upperShare) else { return nil }
        self.layout = layout
        size = area
        origin = .split
    }
}

/// The grip between the halves: dragged it changes their share, tapped twice it makes them equal again.
struct DeckGrip: View {
    /// The coordinate space of the stage, which does not move with the grip.
    static let stageSpace = "StageDeck.stage"
    let share: CGFloat
    let height: CGFloat
    /// The share while the grip is dragged.
    let onDrag: (CGFloat) -> Void
    /// The share the halves keep.
    let onEnd: (CGFloat) -> Void
    /// Where the grip's middle was when the drag began.
    @State private var start: CGFloat?

    var body: some View {
        Capsule()
            .fill(Color(.tertiaryLabel))
            .frame(width: 56, height: 5)
            .frame(maxWidth: .infinity)
            .frame(height: FoldLayout.gripHeight)
            .background(Color(.secondarySystemBackground).ignoresSafeArea(edges: .horizontal))
            // Taller than it is drawn, mostly over the lower half's margin: the remote window's lower edge stays reachable.
            .contentShape(GripArea())
            .gesture(
                DragGesture(minimumDistance: 2, coordinateSpace: .named(Self.stageSpace))
                    .onChanged { value in onDrag(share(at: value)) }
                    .onEnded { value in
                        onEnd(share(at: value))
                        start = nil
                    }
            )
            .onTapGesture(count: 2) { onEnd(FoldLayout.defaultShare) }
            .hoverEffect(.highlight)
            .accessibilityElement()
            .accessibilityLabel(L10n.text("Divider Between the Halves"))
            .accessibilityValue(Double(share).formatted(.percent.precision(.fractionLength(0))))
            .accessibilityAdjustableAction { direction in
                switch direction {
                case .increment: onEnd(FoldLayout.clampedShare(share + 0.05))
                case .decrement: onEnd(FoldLayout.clampedShare(share - 0.05))
                @unknown default: break
                }
            }
            .accessibilityIdentifier("StageSplitGrip")
    }

    private func share(at value: DragGesture.Value) -> CGFloat {
        let from = start ?? (height - FoldLayout.gripHeight) * share + FoldLayout.gripHeight / 2
        if start == nil { start = from }
        return FoldLayout.share(gripAt: from + value.translation.height, height: height)
    }

    private struct GripArea: Shape {
        func path(in rect: CGRect) -> Path { Path(CGRect(x: rect.minX, y: rect.minY - 4, width: rect.width, height: rect.height + 12)) }
    }
}

/// The keyboard with the trackpad under it.
struct DeckKeyboardPanel: View {
    let stage: WindowStage
    let surface: RemoteSurface
    let layout: OnScreenKeyboardLayout

    var body: some View {
        GeometryReader { geometry in
            let area = geometry.size
            // Square keys while they leave the trackpad about two fifths of the height.
            let keyboardHeight = min(area.width / OnScreenKeyboardLayout.unitsWide * CGFloat(OnScreenKeyboardLayout.rowCount), area.height * 0.6)
            VStack(spacing: 8) {
                ScreenKeyboardPanel(keyboard: stage.screenKeyboard, layout: layout, latch: stage.keyPalette.latch)
                    .frame(height: keyboardHeight)
                // The buttons under the thumbs, so that one hand holds one down while the other moves the cursor.
                HStack(spacing: 8) {
                    DeckMouseControl(kind: .button(.left), canvas: surface.canvas).frame(width: area.width * 0.14)
                    DeckTrackpad(canvas: surface.canvas)
                    DeckMouseControl(kind: .wheel, canvas: surface.canvas).frame(width: max(area.width * 0.08, 44))
                    DeckMouseControl(kind: .button(.right), canvas: surface.canvas).frame(width: area.width * 0.14)
                }
            }
            .frame(width: area.width, height: area.height)
        }
        .padding(.horizontal, 4)
        .padding(.bottom, 8)
        // A swipe from the bottom edge starts on the trackpad more often than it is meant for the system.
        .defersSystemGestures(on: .bottom)
    }
}

/// The picture of the drawn keyboard: keys with a trackpad under them.
struct KeyboardTrackpadShape: Shape {
    func path(in rect: CGRect) -> Path {
        let line = StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round)
        var path = Path(roundedRect: CGRect(x: 3, y: 3, width: 18, height: 18), cornerRadius: 3).strokedPath(line)
        for x in [7, 10.33, 13.67, 17] { path.addEllipse(in: CGRect(x: x - 1.1, y: 6, width: 2.2, height: 2.2)) }
        path.addPath(Path { $0.move(to: CGPoint(x: 7, y: 11)); $0.addLine(to: CGPoint(x: 17, y: 11)) }.strokedPath(line))
        path.addPath(Path(roundedRect: CGRect(x: 8, y: 14, width: 8, height: 4), cornerRadius: 1).strokedPath(line))
        let scale = min(rect.width, rect.height) / 24
        return path.applying(CGAffineTransform(translationX: rect.midX - 12 * scale, y: rect.midY - 12 * scale).scaledBy(x: scale, y: scale))
    }
}

/// The panels, side by side. The drawn keyboard's button chooses the kind of keyboard while that is shown.
struct DeckPanelPicker: View {
    let stage: WindowStage
    let settings: ClientSettings
    /// The lower half leaves this device's keyboard to its button among the stage's.
    var panels = DeckPanel.allCases
    /// There is room for a drawn keyboard; otherwise the first panel is a trackpad alone.
    var hasKeyboard = true

    var body: some View {
        HStack(spacing: 0) {
            ForEach(panels, id: \.self) { panel in
                let isShown = stage.deckPanel == panel
                Group {
                    if panel == .keyboard, isShown, hasKeyboard {
                        Menu { ScreenKeyboardPickers(settings: settings) } label: { label(panel, isShown: true, hasMenu: true) }
                    } else {
                        Button { stage.deckPanel = panel } label: { label(panel, isShown: isShown, hasMenu: false) }
                    }
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier(panel.identifier)
                .accessibilityAddTraits(isShown ? .isSelected : [])
            }
        }
        .background(RoundedRectangle(cornerRadius: 8).fill(Color(.tertiarySystemFill)))
    }

    private func label(_ panel: DeckPanel, isShown: Bool, hasMenu: Bool) -> some View {
        HStack(spacing: 3) {
            if panel == .keyboard, hasKeyboard {
                KeyboardTrackpadShape().frame(width: 24, height: 24).accessibilityLabel(panel.title)
            } else {
                Label(panel == .keyboard ? L10n.text("Trackpad") : panel.title,
                      systemImage: panel == .keyboard ? StageMenuModel.touchImage(.trackpad) : panel.image)
                    .labelStyle(.iconOnly)
                    .font(.system(size: 17, weight: .medium))
            }
            if hasMenu { Image(systemName: "chevron.down").font(.system(size: 9, weight: .bold)).accessibilityHidden(true) }
        }
        .foregroundStyle(isShown ? Color.white : Color.accentColor)
        .frame(width: hasMenu ? 52 : 44, height: 36)
        .background { if isShown { RoundedRectangle(cornerRadius: 8).fill(Color.accentColor) } }
        .contentShape(Rectangle())
    }
}

/// Tells the size of the stage and where it is folded, in its own coordinates, whatever the software keyboard covers.
struct StageAreaReader: View {
    struct Area: Equatable {
        var size = CGSize.zero
        var folds: [CGRect] = []
    }
    let onChange: (Area) -> Void

    var body: some View {
        GeometryReader { geometry in
            let area = Area(size: geometry.size, folds: Self.folds(in: geometry))
            Color.clear
                .onChange(of: area, initial: true) { _, area in onChange(area) }
        }
        .ignoresSafeArea(.keyboard)
    }

    /// The fold of an iPhone Duo while it is partly open, with the room to keep clear around it. None on other devices.
    private static func folds(in geometry: GeometryProxy) -> [CGRect] {
        #if DEBUG
        // As on a half folded iPhone Duo, for UI tests in any simulator.
        if ProcessInfo.processInfo.arguments.contains("-DMFolded") {
            return [CGRect(x: 0, y: (geometry.size.height - FoldLayout.duoFoldHeight) / 2, width: geometry.size.width, height: FoldLayout.duoFoldHeight)]
        }
        #endif
        // The version of SwiftUI in the iOS 27.1 SDK (Xcode 27.1); an older SDK does not have these names.
        #if canImport(SwiftUI, _version: 8.0.85)
        if #available(iOS 27.1, *) { return geometry.reservedRegions(kind: .division).map(\.frame) }
        #endif
        return []
    }
}

#if DEBUG
/// How large a point is on this screen, for the iPhone Duo at its real size (`-DMDuoSize`).
@MainActor
enum ScreenScale {
    /// The iPads mini have 326 pixels per inch, every other iPad 264. By the width in pixels where only a mini has it, else by
    /// the model (the iPad mini 5 has the pixels of the larger iPads).
    static func pointsPerInch(of screen: UIScreen) -> CGFloat {
        let native = screen.nativeBounds.width
        guard native > 0 else { return 132 }
        let isMini = native == 1488 || ["iPad11,1", "iPad11,2"].contains(model)
        return (isMini ? 326 : 264) * min(screen.bounds.width, screen.bounds.height) / native
    }

    static var current: CGFloat {
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        return scene.map { pointsPerInch(of: $0.screen) } ?? 132
    }

    private static let model: String = {
        if let simulated = ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"] { return simulated }
        var system = utsname()
        uname(&system)
        return withUnsafeBytes(of: &system.machine) { String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self) }
    }()
}
#endif
