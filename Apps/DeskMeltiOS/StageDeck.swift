import CoreMotion
import DMClient
import DMClientUI
import DMInput
import DMLocalization
import Observation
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

    var image: String {
        switch self {
        case .keyboard: "keyboard"
        case .gamepad: "gamecontroller"
        case .text: "character.cursor.ibeam"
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
    var layout: FoldLayout
    var size: CGSize
    var scale: CGFloat = 1

    /// The halves of a stage of `area`: at its fold, or, on an iPad that lies flat in portrait, as the setting says.
    init?(area: CGSize, folds: [CGRect], isLaidFlat: Bool, laidFlatLayout: LaidFlatLayout, pointsPerInch: CGFloat) {
        if let layout = FoldLayout(size: area, folds: folds) {
            self.layout = layout
            size = area
            return
        }
        guard isLaidFlat, area.height > area.width else { return nil }
        switch laidFlatLayout {
        case .off:
            return nil
        case .fullScreen:
            size = area
        case .duoSize:
            size = FoldLayout.duoSize
            scale = FoldLayout.duoScale(in: area, pointsPerInch: pointsPerInch)
        }
        guard let layout = FoldLayout(withoutFoldIn: size) else { return nil }
        self.layout = layout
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

/// The three panels, side by side. The keyboard's button chooses the kind of keyboard while that is shown.
struct DeckPanelPicker: View {
    let stage: WindowStage
    let settings: ClientSettings

    var body: some View {
        HStack(spacing: 0) {
            ForEach(DeckPanel.allCases, id: \.self) { panel in
                let isShown = stage.deckPanel == panel
                Group {
                    if panel == .keyboard, isShown {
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
            Label(panel.title, systemImage: panel.image)
                .labelStyle(.iconOnly)
                .font(.system(size: 17, weight: .medium))
            if hasMenu { Image(systemName: "chevron.down").font(.system(size: 9, weight: .bold)).accessibilityHidden(true) }
        }
        .foregroundStyle(isShown ? Color.white : Color.accentColor)
        .frame(width: hasMenu ? 52 : 44, height: 36)
        .background { if isShown { RoundedRectangle(cornerRadius: 8).fill(Color.accentColor) } }
        .contentShape(Rectangle())
    }
}

/// Whether the iPad lies flat (`LaidFlatDetector`). Read from the motion sensors, since the device orientation says nothing
/// while its rotation is locked. They run only while the stage is shown and the setting asks for it.
@MainActor @Observable
final class LaidFlatObserver {
    private(set) var isFlat = LaidFlatObserver.isForced
    @ObservationIgnored private var detector = LaidFlatDetector()
    @ObservationIgnored private let motion = CMMotionManager()

    /// UI tests and screenshots in the simulator, which does not move.
    private static var isForced: Bool {
        #if DEBUG
        ProcessInfo.processInfo.arguments.contains("-DMLaidFlat")
        #else
        false
        #endif
    }

    func setRunning(_ isRunning: Bool) {
        guard motion.isDeviceMotionAvailable, isRunning != motion.isDeviceMotionActive else { return }
        guard isRunning else {
            motion.stopDeviceMotionUpdates()
            detector = LaidFlatDetector()
            isFlat = Self.isForced
            return
        }
        motion.deviceMotionUpdateInterval = 0.2
        motion.startDeviceMotionUpdates(to: .main) { [weak self] data, _ in
            guard let z = data?.gravity.z else { return }
            MainActor.assumeIsolated {
                guard let self else { return }
                self.detector.update(gravityZ: z)
                let isFlat = self.detector.isFlat || Self.isForced
                if self.isFlat != isFlat { self.isFlat = isFlat }
            }
        }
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

/// How large a point is on this screen.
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
