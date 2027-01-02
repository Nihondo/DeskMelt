import DMClient
import DMClientUI
import DMInput
import DMLocalization
import DMProtocol
import DMTheme
import SwiftUI
import UniformTypeIdentifiers

/// The remote window on the stage, its dialogs, its overlays and the bar above it.
struct StageView: View {
    let manager: ConnectionManager
    let stage: WindowStage
    let menuModel: StageMenuModel
    @State private var showsSwitcher = false
    @State private var unlockingSurface: RemoteSurface?
    /// The text bar's height when it was last shown: text mode keeps that much room under the window (I-52). Not reset when the
    /// bar leaves, so that the room comes back with the bar's own animation next time.
    @State private var textBarHeight: CGFloat = 0
    /// The hint shown over the stage (G-76): the stage's the first time a window is on it, then the key palette's.
    @State private var hint: OnboardingHint?
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.colorScheme) private var colorScheme
    /// The size of the stage and its fold.
    @State private var area = StageAreaReader.Area()
    /// The upper half's share while the grip is dragged; the setting has it afterwards.
    @State private var draggedShare: CGFloat?
    /// How much of the stage's bottom the software keyboard covers.
    @State private var keyboardHeight: CGFloat = 0

    /// The stage in two halves: folded in the middle, or as the user asked; nil while it is in one piece.
    private var deck: StageDeck? {
        guard area.size.width > 0, !stage.isControlsOnly else { return nil }
        return StageDeck(area: area.size, folds: area.folds, isSplit: stage.isSplitRequested, upperShare: upperShare)
    }

    private var upperShare: CGFloat { draggedShare ?? FoldLayout.clampedShare(manager.settings.stageSplitShare) }
    private var canSplit: Bool { FoldLayout.canSplit(area.size) && FoldLayout(size: area.size, folds: area.folds) == nil }

    /// The stage has or can have the drawn keyboard: in Headless Mode where it is wide enough, otherwise in the lower half.
    private var canDrawKeyboard: Bool {
        stage.isControlsOnly ? area.size.width >= FoldLayout.minimumWidth : canSplit || deck != nil
    }

    var body: some View {
        let deck = deck
        // The window with the bar above it and what floats over it.
        let isWhole = deck == nil && !stage.isControlsOnly
        ZStack(alignment: .bottom) {
            VStack(spacing: 0) {
                if !stage.isBarHidden, isWhole { bar }
                if showsMenuStrip, !stage.isBarHidden, isWhole {
                    // Always there, so that switching between apps does not resize a fitted window.
                    RemoteMenuBarView(model: stage.menus)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(.bar)
                }
                if let surface = stage.current {
                    SurfaceStack(surface: surface, stage: stage, touchMode: touchMode(isInDeck: deck != nil),
                                 scrollsAtEdges: manager.settings.scrollsAtEdgesInTrackpadMode,
                                 longPressDuration: manager.settings.longPressDuration,
                                 closeButtonAction: manager.settings.closeButtonAction) { unlockingSurface = $0 }
                        .id(ObjectIdentifier(surface))
                        // Over the window only (not the bar above it), in either key mode, and not resized by the keyboard.
                        .overlay {
                            // The pad under the palette, so that a palette moved over a corner stays usable.
                            if stage.keyPalette.showsVirtualGamepad, isWhole {
                                VirtualGamepadOverlay(stage: stage)
                                    .transition(.opacity)
                            }
                        }
                        .overlay {
                            if stage.keyPalette.isFloating, isWhole {
                                FloatingKeyPalette(stage: stage, settings: manager.settings, appSettings: { menuModel.showAppSettings() }) { menuModel.sheet = .presets }
                                    .transition(.opacity)
                            }
                        }
                        // Above the fold only the window; the same view as in one piece, so that its canvas stays where it is.
                        .frame(height: deck?.layout.upper.height)
                        // Under the controls: the view keeps the hardware keys and the cursor while nothing of it is seen.
                        .accessibilityHidden(stage.isControlsOnly)
                    if let deck {
                        let lift = lift(of: deck)
                        between(deck)
                            .frame(height: deck.layout.lower.minY - deck.layout.upper.maxY)
                            .onGeometryChange(for: CGFloat?.self) { lift > 0 ? $0.frame(in: .global).minY : nil } action: { stage.textBarTop = $0 }
                            .onDisappear { stage.textBarTop = nil }
                            .offset(y: -lift)
                            .zIndex(2)
                        lowerHalf(surface)
                            .frame(height: deck.layout.lower.height)
                            .offset(y: -lift)
                            .zIndex(1)
                    }
                }
                // Text mode keeps the text bar's room under the window (I-52), keyboard or not: with the keyboard put away the
                // bar stays and the whole window is above it; the keyboard then covers this room and does not resize the window.
                if stage.keyInputMode == .text, isWhole {
                    Color.clear
                        .frame(height: textBarHeight)
                        .allowsHitTesting(false)
                }
            }
            // The software keyboard covers the window instead of shrinking it (which would resize a fitted window);
            // only the text bar rides on the keyboard, and the window's video moves up above it (`RemoteCanvasView`).
            .ignoresSafeArea(.keyboard, edges: .bottom)
            if stage.isBarHidden, isWhole {
                showBarButton
                    .frame(maxHeight: .infinity, alignment: .top)
            }
            if stage.keyInputMode == .text, isWhole {
                textInputBar()
                    .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minY } action: { stage.textBarTop = $0 }
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { textBarHeight = $0 }
                    .onDisappear {
                        stage.textBarTop = nil
                        // The bar is gone: the video takes the keys it may not have got while the field still held them.
                        DispatchQueue.main.async { stage.keySurface?.keyInputModeChanged() }
                    }
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            if let connection = stage.controlled { controlsOnly(connection) }
        }
        // An iPhone Duo at its real size in the middle of an iPad (tests); otherwise the whole stage, as it is.
        .coordinateSpace(name: DeckGrip.stageSpace)
        .frame(width: trialSize(deck)?.width, height: trialSize(deck)?.height)
        .scaleEffect(deck?.scale ?? 1)
        // Never as large as what is in it: the halves are as high as measured here, and would grow with every measurement.
        .frame(minWidth: 0, maxWidth: .infinity, minHeight: 0, maxHeight: .infinity)
        .ignoresSafeArea(deck == nil ? [] : .keyboard, edges: .bottom)
        .background { StageAreaReader { area = $0 } }
        // As large as what the software keyboard leaves of the stage.
        .background { Color.clear.onGeometryChange(for: CGFloat.self) { $0.size.height } action: { keyboardHeight = max(area.size.height - $0, 0) } }
        // The halves follow the finger at once.
        .animation(draggedShare == nil ? DeskMeltTheme.animation : nil, value: deck)
        .onChange(of: !isWhole, initial: true) { _, isShown in stage.isDeckShown = isShown }
        .onChange(of: canSplit, initial: true) { _, canSplit in stage.canSplit = canSplit }
        .onChange(of: canDrawKeyboard, initial: true) { _, canDraw in stage.canDrawKeyboard = canDraw }
        .onDisappear { stage.isDeckShown = false }
        .animation(DeskMeltTheme.animation, value: stage.keyInputMode)
        .animation(DeskMeltTheme.animation, value: stage.isBarHidden)
        .animation(DeskMeltTheme.animation, value: stage.keyPalette.isFloating)
        .animation(DeskMeltTheme.animation, value: stage.keyPalette.showsVirtualGamepad)
        .overlay(alignment: .top) {
            if let hint {
                HintCallout(hint: hint, onShowShortcuts: hint == .stageFirstOpen ? {
                    self.hint = nil
                    menuModel.sheet = .shortcuts
                } : nil) {
                    self.hint = nil
                    offerHints()
                }
                .padding(.top, 72)
                .padding(.horizontal, 16)
                .transition(.opacity)
            }
        }
        .animation(DeskMeltTheme.animation, value: hint)
        // The server's widgets (G-102): over the bar and the key palette, under the sheets.
        .overlay {
            if let hostKey = stage.widgetOverlayHostKey, let connection = manager.connection(hostKey: hostKey) {
                WidgetOverlayContent(connection: connection, close: { menuModel.closeWidgets() },
                                     choose: { menuModel.chooseWidgets(hostKey: hostKey) })
                    .gesture(ThreeFingerSwipe(direction: [.up, .down]) { menuModel.closeWidgets() })
                    .transition(.opacity)
            }
        }
        .animation(DeskMeltTheme.animation, value: stage.widgetOverlayHostKey)
        .onAppear { offerHints() }
        .onChange(of: stage.current != nil) { _, _ in offerHints() }
        .onChange(of: isKeyPaletteShown) { _, _ in offerHints() }
        .onChange(of: menuModel.sheet == nil) { _, _ in offerHints() }
        .background(Color.black.ignoresSafeArea())
        .background { shortcuts }
        .sheet(item: $unlockingSurface) { surface in
            UnlockView(serverName: surface.hostName, unlock: { surface.unlock(password: $0) },
                       close: { unlockingSurface = nil })
        }
        .onChange(of: showsSwitcher || unlockingSurface != nil) { _, isShown in stage.isStageSheetShown = isShown }
        .onDisappear { stage.isStageSheetShown = false }
    }

    // MARK: Below the fold

    private func trialSize(_ deck: StageDeck?) -> CGSize? {
        deck.flatMap { $0.size == area.size ? nil : $0.size }
    }

    /// The room of the lower half's buttons and its text field.
    private static let textPanelHeight: CGFloat = 112

    /// How far the lower half goes up over the window so that the software keyboard leaves its buttons and its text field in
    /// sight: the window keeps its size, and its video moves up as it does for the text bar of one screen.
    private func lift(of deck: StageDeck) -> CGFloat {
        guard stage.deckPanel == .text, keyboardHeight > 0 else { return 0 }
        let needed = Self.textPanelHeight - (deck.layout.lower.height - keyboardHeight / deck.scale)
        return min(max(needed, 0), deck.layout.upper.height)
    }

    /// The trackpad below the fold needs the cursor, whatever the app's touch mode is.
    private func touchMode(isInDeck: Bool) -> TouchMode {
        stage.isControlsOnly || (isInDeck && stage.deckPanel == .keyboard) ? .trackpad : stage.keyPalette.touchMode
    }

    /// Nothing on a fold; the grip where the user split the stage.
    @ViewBuilder private func between(_ deck: StageDeck) -> some View {
        if deck.origin == .split {
            DeckGrip(share: upperShare, height: deck.size.height) { draggedShare = $0 } onEnd: {
                manager.settings.stageSplitShare = Double($0)
                draggedShare = nil
            }
        } else {
            Color.black
        }
    }

    /// The stage's buttons with the key palette, and the panel.
    private func lowerHalf(_ surface: RemoteSurface) -> some View {
        VStack(spacing: 6) {
            HStack(spacing: 2) {
                stageButtons(isInDeck: true).font(.title3)
                paletteRow
                stopViewingButton.font(.title3)
            }
            .labelStyle(.iconOnly)
            .padding(.horizontal, 8)
            .padding(.top, 4)
            switch stage.deckPanel {
            case .keyboard:
                DeckKeyboardPanel(stage: stage, surface: surface, layout: screenKeyboardLayout(isWindowsServer: surface.serverPlatform == .windows))
            case .gamepad:
                VirtualGamepadOverlay(stage: stage, hasOwnArea: true)
            case .text:
                // This device's keyboard comes up under it.
                textInputBar(showsPalette: false)
                    .onDisappear { DispatchQueue.main.async { stage.keySurface?.keyInputModeChanged() } }
                Spacer(minLength: 0)
            }
        }
        .background(Color(.secondarySystemBackground).ignoresSafeArea(edges: [.bottom, .horizontal]))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("StageDeck")
    }

    /// The key palette where it has its place.
    @ViewBuilder var paletteRow: some View {
        KeyPalettePresetMenu(keyPalette: stage.keyPalette, canFloat: false, setFloating: { _ in }, appSettings: { menuModel.showAppSettings() }) {
            menuModel.sheet = .presets
        }
        ScrollView(.horizontal) {
            KeyPaletteKeys(keyPalette: stage.keyPalette)
                // Beside the panel a message covers in "Headless Mode".
                .disabled(stage.isControlsOnly && isInputStopped)
        }
        .scrollIndicators(.hidden)
        .scrollDismissesKeyboard(.never)
        .frame(height: 38)
    }

    func unlock(_ surface: RemoteSurface) { unlockingSurface = surface }

    func screenKeyboardLayout(isWindowsServer: Bool) -> OnScreenKeyboardLayout {
        let settings = manager.settings
        let kind = OnScreenKeyboardLayout.Kind(
            setting: settings.screenKeyboardLayout == .automatic ? settings.keyboardLayout : settings.screenKeyboardLayout,
            identified: settings.identifiedKeyboard?.keyboardType, isJapanese: Locale.preferredLanguages.first?.hasPrefix("ja") == true)
        return OnScreenKeyboardLayout(kind, style: settings.screenKeyboardStyle, isWindowsServer: isWindowsServer)
    }

    func textInputBar(showsPalette: Bool = true) -> TextInputBar {
        // Behind the server's widgets the field gives up the keys, which would type into the remote window (I-62).
        TextInputBar(isActive: stage.isPresented && stage.widgetOverlayHostKey == nil && !isInputStopped, isTextMode: { stage.keyInputMode == .text }, textModeEntry: stage.textModeEntries, keyPalette: stage.keyPalette,
                     remapRules: { stage.keyRemapRules(stage.keySurface?.serverPlatform ?? .macOS) },
                     wireCode: { stage.wireKeyCode(forHIDUsage: $0) }, showsPalette: showsPalette,
                     setFloating: { stage.setKeyPaletteFloating($0) }, appSettings: { menuModel.showAppSettings() }) { menuModel.sheet = .presets }
    }

    /// A message over the window says that it takes no input: the software keyboard goes, since on an iPhone it covered the
    /// message's buttons (W-136). Not while reconnecting, which is short and has no button.
    var isInputStopped: Bool {
        switch stage.current?.status {
        case nil, .reconnecting: false
        default: true
        }
    }

    /// The key palette is on the screen: floating over the window, or docked in the text bar.
    private var isKeyPaletteShown: Bool {
        stage.current != nil && !stage.isControlsOnly && (stage.keyPalette.isFloating || stage.keyInputMode == .text)
    }

    /// Shows the next hint that has not been seen, one at a time and never under a sheet (G-76).
    private func offerHints() {
        guard hint == nil, menuModel.sheet == nil, stage.current != nil, !stage.isControlsOnly, !OnboardingRule.isSuppressedOnThisDevice else { return }
        let settings = manager.settings
        let next = OnboardingRule.hint(for: .stageOpened, seenHints: settings.seenHints)
            ?? (isKeyPaletteShown ? OnboardingRule.hint(for: .keyPaletteShown, seenHints: settings.seenHints) : nil)
        guard let next else { return }
        settings.seenHints = OnboardingRule.marking(next, seen: settings.seenHints)
        hint = next
    }

    private var bar: some View {
        Group {
            if canSplit {
                barRow(.title)
            } else {
                ViewThatFits(in: .horizontal) {
                    barRow(.title)
                    barRow(.buttons)
                    barRow(.tightButtons)
                    VStack(spacing: 4) {
                        HStack(spacing: 2) {
                            serversButton
                            switcherButton
                            optionsButton
                            titleButton
                            stopViewingButton
                        }
                        HStack(spacing: 12) { inputButtons(isInDeck: false) }.frame(maxWidth: .infinity)
                    }
                    .padding(.horizontal, 8)
                }
            }
        }
        .labelStyle(.iconOnly)
        .font(.title3)
        .padding(.vertical, 8)
        .background(.bar)
    }

    private enum BarRow {
        /// The buttons, the window's title, and what puts the bar and the window away at the right end.
        case title
        /// No room for a title, such as an iPhone held upright.
        case buttons
        /// The same on a narrow iPhone: the buttons side by side without gaps.
        case tightButtons
    }

    /// The stage's buttons from the left, as the lower half has them, and at the right end the window's title, in the room that
    /// the key palette takes there, and its × (I-73, I-74, I-77).
    private func barRow(_ row: BarRow) -> some View {
        let spacing: CGFloat = row == .tightButtons ? 0 : 2
        let count = CGFloat(stageButtonCount + 1)
        let buttonsWidth = count * 44 + (count - 1) * spacing
        return HStack(spacing: spacing) {
            stageButtons(isInDeck: false)
            if row == .title {
                titleButton
                if hasRoomForHideButton { hideBarButton }
            } else {
                Spacer(minLength: 0)
            }
            stopViewingButton
        }
        .frame(minWidth: buttonsWidth + (row == .title ? 2 + Self.minimumTitleWidth : 0), maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, row == .tightButtons ? 4 : 8)
    }

    /// The buttons at the left. Budget for Paste even when sharing is off, so that toggling it does not change the chosen row.
    private var stageButtonCount: Int { (showsMenuButton ? 6 : 5) + keyboardButtons.count }

    /// Only where the title keeps its width; the "…" menu has the row everywhere.
    private var hasRoomForHideButton: Bool { area.size.width >= CGFloat(stageButtonCount + 2) * 46 + 16 + Self.minimumTitleWidth }

    private var hideBarButton: some View {
        Button { stage.isBarHidden = true } label: { Image(systemName: "chevron.up").frame(minWidth: 44, minHeight: 44) }
            .tint(.primary)
            .accessibilityLabel(L10n.text("Hide Toolbar"))
            .help(L10n.text("Hide Toolbar"))
            .accessibilityIdentifier("StageHideToolbar")
    }

    /// Ends the viewing only, whatever the setting "Close Button" says: the window stays open on the remote machine. The window
    /// is the one that was shown when the button was drawn.
    private var stopViewingButton: some View {
        let surface = stage.current
        return Button { if let surface { stage.stopViewing(surface) } } label: {
            Image(systemName: "xmark").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
        }
        .tint(.primary)
        .accessibilityLabel(L10n.text("Stop Viewing Window"))
        .accessibilityValue(surface?.title ?? "")
        .help(L10n.text("Stop Viewing Window"))
        .accessibilityIdentifier("StageStopViewing")
    }

    private static let minimumTitleWidth: CGFloat = 100

    /// The title opens the window switcher too. Its ideal width is its least one: a long title is cut, it does not cost the row.
    private var titleButton: some View {
        Button { showsSwitcher = true } label: {
            VStack(alignment: .trailing, spacing: 0) {
                Text(stage.current?.title ?? "").font(.headline)
                Text(subtitle).font(.caption).foregroundStyle(.secondary)
            }
            .lineLimit(1)
            .padding(.horizontal, 8)
            .frame(minWidth: Self.minimumTitleWidth, idealWidth: Self.minimumTitleWidth, maxWidth: .infinity, minHeight: 44,
                   alignment: .trailing)
            .contentShape(Rectangle())
        }
        .tint(.primary)
        // The window switcher says it.
        .accessibilityHidden(true)
    }

    /// The same buttons in the same order and at the same place in one piece and in the lower half (I-73).
    @ViewBuilder private func stageButtons(isInDeck: Bool) -> some View {
        serversButton
        switcherButton
        inputButtons(isInDeck: isInDeck)
        optionsButton
    }

    private var serversButton: some View {
        Button { stage.isPresented = false } label: {
            Label(L10n.text("Servers"), systemImage: "sidebar.left").frame(minWidth: 44, minHeight: 44)
        }
        .accessibilityIdentifier("StageServers")
    }

    /// This device's keyboard, the drawn one with the trackpad where the stage can be in two halves, and the game pad.
    private var keyboardButtons: [StageInputState.Button] {
        StageInputState.buttons(hasHalves: canSplit || deck != nil, width: area.size.width)
    }

    @ViewBuilder private func inputButtons(isInDeck: Bool) -> some View {
        if isInDeck || showsMenuButton { RemoteMenuButton(model: stage.menus).frame(minWidth: 44, minHeight: 44) }
        if manager.settings.sharesClipboard { pasteButton.frame(minWidth: 44, minHeight: 44) }
        StageInputButtons(stage: stage, buttons: keyboardButtons)
        // The trackpad in the lower half has its own way to point.
        touchButton.disabled(isInDeck && stage.deckPanel == .keyboard)
    }

    /// Where the stage can be split the button keeps its place beside the strip, as the lower half has no strip.
    private var showsMenuButton: Bool { canSplit || !showsMenuStrip }

    var optionsButton: some View {
        Menu {
            let snapshot = menuModel.snapshot()
            StageMenuRows(entries: menuModel.entries(in: snapshot)) { menuModel.perform($0, in: snapshot) }
        } label: {
            Label(L10n.text("Window Options"), systemImage: "ellipsis.circle").frame(minWidth: 44, minHeight: 44)
        }
        .menuOrder(.fixed)
        .accessibilityIdentifier("WindowOptions")
    }

    /// One tap switches between pointing with the finger (Touch) and the cursor (Trackpad); a long press opens the menu, which
    /// also offers the app's default.
    private var touchButton: some View {
        let mode = stage.keyPalette.touchMode
        return Menu {
            let snapshot = menuModel.snapshot()
            Section(snapshot.appName) {
                StageMenuRows(entries: menuModel.touchEntries(in: snapshot)) { menuModel.perform($0, in: snapshot) }
            }
        } label: {
            Label(L10n.text("Touch"), systemImage: StageMenuModel.touchImage(mode))
                .frame(minWidth: 44, minHeight: 44)
        } primaryAction: {
            menuModel.perform(mode == .trackpad ? .touchOneFinger : .touchTrackpad, in: menuModel.snapshot())
        }
        .menuOrder(.fixed)
        .accessibilityIdentifier("TouchMode")
        .accessibilityValue(StageMenuModel.touchName(mode) + " — " + stage.keyPalette.appName)
        .help(StageMenuModel.touchName(mode) + " — " + stage.keyPalette.appName)
    }

    /// While the bar is hidden: a faint handle at the top edge that brings it back, over the window's own top edge.
    private var showBarButton: some View {
        Button {
            stage.isBarHidden = false
        } label: {
            Image(systemName: "chevron.compact.down")
                .font(.title2.weight(.semibold))
                .foregroundStyle(.white)
                .frame(width: 64, height: 28)
                .background(.black.opacity(0.35), in: Capsule())
                .opacity(0.45)
                .frame(minWidth: 88, minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(L10n.text("Show Toolbar"))
        .accessibilityIdentifier("ShowToolbar")
    }

    /// iPads before iPadOS 26 show the remote menus as a strip below the bar. The iPad's own menu bar shows them on
    /// later versions (`RemoteMenuBar`), and an iPhone has no room for a strip: both get a Menus button instead.
    private var showsMenuStrip: Bool {
        guard sizeClass == .regular else { return false }
        if #available(iOS 26, *) { return UIDevice.current.userInterfaceIdiom != .pad }
        return true
    }

    /// Pastes what this device copied into the remote window: makes it the remote clipboard, then presses ⌘V there.
    /// iOS alerts whenever an app reads what another app copied, except through this button, so the clipboard does not
    /// go to the remote Mac by itself as it does from a Mac.
    var pasteButton: some View {
        StagePasteButton { providers in
            Task { @MainActor in
                guard let content = await IOSClipboard.content(from: providers) else { return }
                #if DEBUG
                if DemoWindow.isRequested, ProcessInfo.processInfo.arguments.contains("-DMPasteTest") {
                    if let data = content.representations.first(where: { $0.type == UTType.utf8PlainText.identifier })?.data,
                       let text = String(data: data, encoding: .utf8) { DemoInputLog.shared.note("pasted text: " + text) }
                    return
                }
                #endif
                guard let surface = stage.keySurface,
                      let connection = manager.connection(hostKey: surface.hostKey) else { return }
                connection.sendClipboard(content)
                // The server sets its pasteboard on its main thread; ⌘V must not overtake it.
                try? await Task.sleep(for: .milliseconds(150))
                for isDown in [true, false] {
                    surface.send(.key(keyCode: 0x09, isDown: isDown, isRepeat: false, modifiers: ModifierKey.commandMask))
                }
            }
        }
        // The system's control keeps the colors it was made with: made again when the appearance changes.
        .id(colorScheme)
        .frame(width: 44, height: 44)
    }

    private var switcherButton: some View {
        Button { showsSwitcher = true } label: {
            Image(systemName: "macwindow.on.rectangle").frame(minWidth: 44, minHeight: 44)
        }
        .accessibilityLabel(L10n.text("Windows"))
        .accessibilityValue((stage.current?.title ?? "") + " — " + subtitle)
        .help((stage.current?.title ?? "") + " — " + subtitle)
        .accessibilityIdentifier("WindowSwitcher")
        .popover(isPresented: $showsSwitcher) {
            WindowSwitcherView(stage: stage) { showsSwitcher = false }
                .frame(minWidth: 320, minHeight: 360)
                .presentationCompactAdaptation(.sheet)
        }
    }

    private var subtitle: String {
        guard let surface = stage.current else { return "" }
        return "\(surface.appSurface.remoteWindow.appName) — \(surface.hostName)"
    }

    /// ⌃⌥⌘ shortcuts stay on this device (`KeyForwardingPolicy`).
    private var shortcuts: some View {
        Group {
            Button(L10n.text("Next Window")) { stage.showNext() }
                .keyboardShortcut(.rightArrow, modifiers: [.control, .option, .command])
            Button(L10n.text("Previous Window")) { stage.showPrevious() }
                .keyboardShortcut(.leftArrow, modifiers: [.control, .option, .command])
            Button(L10n.text("Stop Viewing Window")) { if stage.isControlsOnly { stage.leaveControlsOnly() } else { stage.current?.close() } }
                .keyboardShortcut("w", modifiers: [.control, .option, .command])
            Button(L10n.text("Show Widgets")) { menuModel.toggleWidgets() }
                .keyboardShortcut("g", modifiers: [.control, .option, .command])
            if stage.widgetOverlayHostKey != nil {
                Button(L10n.text("Close Widgets")) { menuModel.closeWidgets() }
                    .keyboardShortcut(.cancelAction)
            }
        }
        .opacity(0)
        .accessibilityHidden(true)
    }
}

/// A swipe of three fingers in one direction, for the widgets over the stage.
private struct ThreeFingerSwipe: UIGestureRecognizerRepresentable {
    let direction: UISwipeGestureRecognizer.Direction
    let action: () -> Void

    func makeUIGestureRecognizer(context: Context) -> UISwipeGestureRecognizer {
        let swipe = UISwipeGestureRecognizer()
        swipe.direction = direction
        swipe.numberOfTouchesRequired = 3
        return swipe
    }

    func handleUIGestureRecognizerAction(_ recognizer: UISwipeGestureRecognizer, context: Context) {
        if recognizer.state == .ended { action() }
    }
}

/// The native control, since PasteButton keeps a smaller intrinsic touch target. Its disc fills the control, so the control is
/// smaller than its place, clear of the buttons beside it, and takes the touches of the whole place.
private struct StagePasteButton: UIViewRepresentable {
    let onPaste: ([NSItemProvider]) -> Void

    func makeCoordinator() -> PasteTarget { PasteTarget(onPaste: onPaste) }

    func makeUIView(context: Context) -> UIView {
        let configuration = UIPasteControl.Configuration()
        configuration.displayMode = .iconOnly
        configuration.cornerStyle = .capsule
        // As the buttons beside it. The system draws no clear background (it comes out black), so it is a disc a little lighter
        // than the bars; in the dark the bars are as black as the secondary background.
        configuration.baseForegroundColor = UIColor(DeskMeltTheme.brand)
        configuration.baseBackgroundColor = UIColor { $0.userInterfaceStyle == .dark ? .systemGray4 : .secondarySystemBackground }
        let control = Control(configuration: configuration)
        control.target = context.coordinator
        control.accessibilityIdentifier = "StagePaste"
        let place = UIView(frame: CGRect(origin: .zero, size: Self.size))
        control.frame = place.bounds.insetBy(dx: Control.margin, dy: Control.margin)
        place.addSubview(control)
        return place
    }

    func updateUIView(_ view: UIView, context: Context) { context.coordinator.onPaste = onPaste }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UIView, context: Context) -> CGSize? { Self.size }

    private static let size = CGSize(width: 44, height: 44)

    private final class Control: UIPasteControl {
        static let margin: CGFloat = 5
        private var place: CGRect { bounds.insetBy(dx: -Self.margin, dy: -Self.margin) }
        override func point(inside point: CGPoint, with event: UIEvent?) -> Bool { place.contains(point) }
        override var accessibilityFrame: CGRect {
            get { UIAccessibility.convertToScreenCoordinates(place, in: self) }
            set {}
        }
    }

    final class PasteTarget: UIView {
        var onPaste: ([NSItemProvider]) -> Void
        init(onPaste: @escaping ([NSItemProvider]) -> Void) {
            self.onPaste = onPaste
            super.init(frame: .zero)
            pasteConfiguration = UIPasteConfiguration(acceptableTypeIdentifiers: (IOSClipboard.types + [.image]).map(\.identifier))
        }
        required init?(coder: NSCoder) { nil }
        override func paste(itemProviders: [NSItemProvider]) { onPaste(itemProviders) }
    }
}

extension RemoteSurface: Identifiable {
    nonisolated var id: ObjectIdentifier { ObjectIdentifier(self) }
}

/// A window's canvas with its dialogs floating over it and its overlays.
private struct SurfaceStack: View {
    let surface: RemoteSurface
    let stage: WindowStage
    let touchMode: TouchMode
    let scrollsAtEdges: Bool
    let longPressDuration: TimeInterval
    let closeButtonAction: CloseButtonAction
    let requestUnlock: (RemoteSurface) -> Void

    var body: some View {
        GeometryReader { geometry in
            // Dialogs follow where the window's video is (zoom and pan in keep mode).
            let _ = surface.layoutRevision
            // What the keyboard and the text bar cover; dialogs stay above it. With the keyboard put away the bar's top is the
            // canvas's bottom (I-52): a rounding remainder must not count as covered (it would start following the caret).
            let coveredHeight = max(0, geometry.frame(in: .global).maxY - (stage.textBarTop ?? .infinity))
            let obscured = coveredHeight < 0.5 ? 0 : coveredHeight
            let visible = CGSize(width: geometry.size.width, height: max(geometry.size.height - obscured, 1))
            let visibleRect = CGRect(origin: .zero, size: visible)
            // Placed here and handed over as data: `ForEach` skips its content when what it captures is unchanged, and
            // the window's video frame is UIKit state that SwiftUI does not see change.
            let dialogs = surface.children.map { DialogPlacement(surface: $0, frame: dialogFrame($0, in: visible)) }
            // The map of the window's video, while part of it is out of sight (zoomed in, or behind the keyboard).
            let navigator = surface.canvas.navigator
            ZStack {
                CanvasView(isSeen: !stage.isControlsOnly, canvas: surface.canvas, touchMode: touchMode, scrollsAtEdges: scrollsAtEdges,
                           longPressDuration: longPressDuration, obscuredBottom: obscured)
                if surface.isDropTargeted {
                    dropTargetHighlight(in: surface.canvas.displayedVideoFrame, cornerRadius: 8)
                }
                // A child on a stage of its own has a close button only, as when it floats.
                windowButtons(of: surface, shownAt: surface.canvas.displayedVideoFrame, isDialog: surface.parentStreamID != nil,
                              visible: visibleRect)
                ForEach(dialogs) { dialog in
                    CanvasView(isSeen: !stage.isControlsOnly, canvas: dialog.surface.canvas, touchMode: touchMode, scrollsAtEdges: scrollsAtEdges,
                               longPressDuration: longPressDuration)
                        .frame(width: dialog.frame.width, height: dialog.frame.height)
                        .position(x: dialog.frame.midX, y: dialog.frame.midY)
                        .shadow(radius: 20)
                        // Trackpad mode: fingers move the window's one cursor, which goes over the dialog (I-60).
                        .allowsHitTesting(touchMode != .trackpad)
                    if dialog.surface.isDropTargeted {
                        dropTargetHighlight(in: dialog.frame, cornerRadius: 10)
                    }
                    windowButtons(of: dialog.surface, shownAt: dialog.frame, isDialog: true, visible: visibleRect)
                }
                // The cursor over everything the window shows, its buttons included (I-60); the statistics and the status
                // are above it.
                CursorLayerView(canvases: [surface.canvas] + dialogs.map(\.surface.canvas), revision: surface.layoutRevision)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
            .frame(width: geometry.size.width, height: geometry.size.height)
            .clipped()
            .overlay(alignment: surface.statisticsCorner.alignment) {
                statistics.padding(.bottom, surface.statisticsCorner.isTop ? 0 : obscured)
            }
            .overlay(alignment: surface.statisticsCorner == .bottomTrailing ? .bottomLeading : .bottomTrailing) {
                navigatorView(navigator, isShown: surface.canvas.isNavigatorShown).padding(.bottom, obscured)
            }
            .overlay(alignment: .bottom) {
                // A child's transfers are in its window's list.
                if !surface.transferSurface.transferList.entries.isEmpty {
                    TransferListView(list: surface.transferSurface.transferList)
                        .padding(.horizontal, 12)
                        .padding(.bottom, obscured + 12)
                        .accessibilityIdentifier("TransferList")
                }
            }
            .overlay { SurfaceStatus(surface: surface, requestUnlock: requestUnlock) }
        }
    }

    private func dropTargetHighlight(in rect: CGRect, cornerRadius: CGFloat) -> some View {
        let target = rect.isEmpty ? .zero : rect
        return RoundedRectangle(cornerRadius: cornerRadius)
            .strokeBorder(Color.accentColor, lineWidth: 3)
            .background(RoundedRectangle(cornerRadius: cornerRadius).fill(Color.accentColor.opacity(0.12)))
            .frame(width: target.width, height: target.height)
            .position(x: target.midX, y: target.midY)
            .allowsHitTesting(false)
            .accessibilityLabel(L10n.text("Drop Files to Send"))
            .accessibilityIdentifier("DropTargetHighlight")
    }

    @ViewBuilder
    private func navigatorView(_ navigator: ViewportNavigator?, isShown: Bool) -> some View {
        Group {
            if let navigator, isShown {
                ViewportNavigatorView(navigator: navigator, canvas: surface.canvas)
                    .padding(12)
                    .transition(.opacity)
            }
        }
        .animation(.easeInOut(duration: 0.3), value: navigator != nil && isShown)
    }

    @ViewBuilder
    private var statistics: some View {
        if surface.showsStatistics, !surface.overlay.lines.isEmpty {
            StatisticsOverlay(content: surface.overlay)
                .padding(8)
                .allowsHitTesting(false)
        }
    }

    /// The window's close, minimize and zoom buttons where the remote ones are: macOS covers those of captured windows
    /// with its sharing indicator, whose menu cannot be captured (S13). Close stops viewing the window or closes it on
    /// the remote Mac (`ClientSettings.closeButtonAction`), and touching and holding it always closes it there; minimize
    /// hides it there and stops viewing it; zoom switches between fitting the window to the screen and keeping its size.
    /// Dialogs get only close.
    @ViewBuilder
    private func windowButtons(of window: RemoteSurface, shownAt shown: CGRect, isDialog: Bool, visible: CGRect) -> some View {
        if let bounds = RemoteCloseButton.target(bounds: window.remoteWindow.closeButtonBounds, windowSize: window.remoteWindow.frame.size,
                                                 serverPlatform: window.serverPlatform, isDisplay: window.remoteWindow.isDisplay,
                                                 isChild: window.parentStreamID != nil),
           shown.width > 0 {
            // In trackpad mode a touch moves the cursor, wherever it is: the cursor's click is taken instead
            // (`RemoteSurface.takeRemoteCloseClick`), so no clear button lies over the video (review R4).
            if touchMode != .trackpad {
                // A Windows window's own close button is in the video: a touch on it follows the Close Button setting like the
                // Mac and Windows clients' (a clear button over it; touch and hold closes it there).
                let scale = shown.width / window.remoteWindow.frame.width
                let frame = CGRect(x: shown.minX + bounds.minX * scale, y: shown.minY + bounds.minY * scale,
                                   width: bounds.width * scale, height: bounds.height * scale)
                let part = frame.intersection(visible)
                if !part.isNull, !part.isEmpty {
                    let closesOnRemote = closeButtonAction == .closeRemote
                    WindowButton(kind: .close, scale: scale, tappableRegion: part.offsetBy(dx: -frame.minX, dy: -frame.minY),
                                 closesOnRemote: closesOnRemote, clearSize: frame.size,
                                 onLongPress: { Self.close(window, setting: closeButtonAction, isForced: true) }) {
                        Self.close(window, setting: closeButtonAction, isForced: false)
                    }
                    .position(x: frame.midX, y: frame.midY)
                }
            }
        } else if !window.remoteWindow.isDisplay, let origin = window.remoteWindow.closeButtonOrigin, window.remoteWindow.frame.width > 0,
           shown.width > 0 {
            let scale = shown.width / window.remoteWindow.frame.width
            // Buttons are 16 pt, 23 pt apart; the indicator reaches about 12 pt beyond the outer ones. It is as wide for
            // windows that can only be closed, so the background always spans three buttons.
            let center = CGPoint(x: shown.minX + (origin.x + 8) * scale, y: shown.minY + (origin.y + 8) * scale)
            let reach = 46 * scale
            if let background = window.remoteWindow.buttonBackground {
                Capsule()
                    .fill(Color(red: background.red, green: background.green, blue: background.blue))
                    .frame(width: reach + 24 * scale, height: 26 * scale)
                    .position(x: center.x + reach / 2, y: center.y)
                    .allowsHitTesting(false)
            }
            let closesOnRemote = closeButtonAction == .closeRemote
            // A button the video was scrolled away from (behind the bar, under the keyboard) has nothing to touch.
            let closeCenter = center
            if let region = tappableRegion(centeredAt: closeCenter, scale: scale, visible: visible) {
                WindowButton(kind: .close, scale: scale, tappableRegion: region, closesOnRemote: closesOnRemote,
                             onLongPress: { Self.close(window, setting: closeButtonAction, isForced: true) }) {
                    Self.close(window, setting: closeButtonAction, isForced: false)
                }
                .position(closeCenter)
            }
            if !isDialog {
                let minimizeCenter = CGPoint(x: center.x + 23 * scale, y: center.y)
                if let region = tappableRegion(centeredAt: minimizeCenter, scale: scale, visible: visible) {
                    WindowButton(kind: .minimize, scale: scale, tappableRegion: region) { window.minimizeOnRemote() }
                        .position(minimizeCenter)
                }
                let zoomCenter = CGPoint(x: center.x + 46 * scale, y: center.y)
                if let region = tappableRegion(centeredAt: zoomCenter, scale: scale, visible: visible) {
                    WindowButton(kind: .zoom, scale: scale, tappableRegion: region) {
                        window.sizeMode = window.sizeMode == .fit ? .keep : .fit
                    }
                    .position(zoomCenter)
                }
            }
        }
    }

    /// Follows the Close Button setting, or with `isForced` (touch and hold) closes the window on the remote machine; while it
    /// cannot be reached (reconnecting, locked) it only stops viewing it, as every client does (P-window-close-action).
    private static func close(_ window: RemoteSurface, setting: CloseButtonAction, isForced: Bool) {
        switch WindowCloseAction.resolve(requested: setting, isReachable: window.status == nil, isForced: isForced) {
        case .closeRemote: window.closeOnRemote()
        case .stopViewing: window.close()
        }
    }

    /// The part of a window button's touch target that is on the stage, in the target's own coordinates; nil when none is.
    private func tappableRegion(centeredAt center: CGPoint, scale: CGFloat, visible: CGRect) -> CGRect? {
        let size = WindowButton.targetSize(scale: scale)
        let target = CGRect(x: center.x - size.width / 2, y: center.y - size.height / 2, width: size.width, height: size.height)
        let part = target.intersection(visible)
        guard !part.isNull, !part.isEmpty else { return nil }
        return part.offsetBy(dx: -target.minX, dy: -target.minY)
    }

    /// A dialog where it is on the remote Mac relative to its window, at the scale the window is shown at, kept on the
    /// stage (scaled down if it does not fit there).
    private func dialogFrame(_ child: RemoteSurface, in space: CGSize) -> CGRect {
        let parent = surface.remoteWindow.frame
        let dialog = child.remoteWindow.frame
        // Nothing is seen of it with the controls only: the cursor goes where the dialog is on the server, also outside the window.
        let video = surface.canvas.displayedVideoFrame
        if stage.isControlsOnly, parent.width > 0 {
            let scale = video.width / parent.width
            return CGRect(x: video.minX + (dialog.minX - parent.minX) * scale, y: video.minY + (dialog.minY - parent.minY) * scale,
                          width: dialog.width * scale, height: dialog.height * scale)
        }
        // The rule is shared with Android (P-dialog-frame, `DialogFrame`).
        return DialogFrame.place(parentWidth: parent.width, offsetX: dialog.minX - parent.minX, offsetY: dialog.minY - parent.minY,
                                 size: dialog.size, shown: video, space: space) ?? .zero
    }
}

/// The message of a window that cannot be used now, with its buttons.
struct SurfaceStatus: View {
    let surface: RemoteSurface
    let requestUnlock: (RemoteSurface) -> Void

    var body: some View {
        if let status = surface.status {
            StatusOverlay(text: status.message, kind: kind(status), action: action(status), secondaryAction: secondaryAction(status))
                .padding(24)
        }
    }

    private func kind(_ status: WindowStatus) -> StatusOverlay.Kind {
        switch status {
        case .reconnecting: .reconnecting
        case .locked, .lockedAtServer: .locked
        case .sessionInactive, .inputBlocked, .secureDesktopAtServer, .systemDialog, .elevatedWindowConsent, .elevatedPromptConsent,
             .elevatedPromptOnDisplay: .other
        }
    }

    private func action(_ status: WindowStatus) -> (title: String, perform: () -> Void)? {
        switch status {
        case .locked: (L10n.text("Unlock…"), { requestUnlock(surface) })
        case .inputBlocked: (L10n.text("OK"), { surface.onStatusAction?() })
        case .elevatedWindowConsent, .elevatedPromptConsent: (L10n.text("Allow"), { surface.onElevatedConsent?() })
        case .systemDialog: (L10n.text("Open Entire Screen"), { surface.onStatusAction?() })
        case .elevatedPromptOnDisplay where surface.canOpenDisplay: (L10n.text("Open Entire Screen"), { surface.onStatusAction?() })
        default: nil
        }
    }

    /// Open Entire Screen beside Unlock… while the lock screen is on the main display (M-20), Not Now beside Allow (W-136).
    private func secondaryAction(_ status: WindowStatus) -> (title: String, perform: () -> Void)? {
        switch status {
        case .locked where surface.canOpenDisplay: (L10n.text("Open Entire Screen"), { surface.onStatusAction?() })
        case .elevatedWindowConsent: (L10n.text("Not Now"), { surface.onStatusAction?() })
        default: nil
        }
    }
}

/// A clear layer over a window's canvas, its dialogs and their buttons, on which their cursors are drawn
/// (`RemoteVideoView.cursorHost`): a cursor drawn in a canvas went under the buttons drawn over it (I-60).
private struct CursorLayerView: UIViewRepresentable {
    let canvases: [RemoteCanvasView]
    /// Changes when the video or a dialog moves: the cursors are placed again.
    let revision: Int

    /// The layer's view, which knows whose cursors it holds.
    final class HostView: UIView {
        let clients = NSHashTable<RemoteVideoView>.weakObjects()
        /// SwiftUI took the layer down: a `host` still on its way (`updateUIView` defers it) does nothing, so that no
        /// canvas is left lent to a layer that is gone (review c31532d..09b174a, agy R14).
        private var isDismantled = false

        func host(_ videos: [RemoteVideoView]) {
            guard !isDismantled else { return }
            for video in clients.allObjects where !videos.contains(where: { $0 === video }) {
                release(video)
            }
            for video in videos {
                clients.add(video)
                video.cursorHost = self
                video.refreshCursor()
            }
        }

        func releaseAll() {
            isDismantled = true
            clients.allObjects.forEach(release)
        }

        private func release(_ video: RemoteVideoView) {
            clients.remove(video)
            // A canvas the stage shows again may have another layer by now.
            if video.cursorHost === self { video.cursorHost = nil }
        }
    }

    func makeUIView(context: Context) -> HostView {
        let view = HostView()
        view.isUserInteractionEnabled = false
        view.backgroundColor = .clear
        return view
    }

    func updateUIView(_ view: HostView, context: Context) {
        // After this layout pass: the dialogs' canvases may only now be where SwiftUI put them.
        let videos = canvases.map(\.videoView)
        DispatchQueue.main.async { [weak view] in view?.host(videos) }
    }

    static func dismantleUIView(_ view: HostView, coordinator: ()) {
        view.releaseAll()
    }
}

/// A dialog and where it floats on the stage.
private struct DialogPlacement: Identifiable {
    let surface: RemoteSurface
    let frame: CGRect
    var id: ObjectIdentifier { ObjectIdentifier(surface) }
}

/// Puts a canvas, which lives as long as its remote window, into SwiftUI.
private struct CanvasView: UIViewRepresentable {
    /// False under the controls of "Headless Mode", where VoiceOver must not find it (SwiftUI does not hide a UIKit view's element).
    let isSeen: Bool
    let canvas: RemoteCanvasView
    let touchMode: TouchMode
    let scrollsAtEdges: Bool
    let longPressDuration: TimeInterval
    var obscuredBottom: CGFloat = 0

    func makeUIView(context: Context) -> RemoteCanvasView { canvas }

    func updateUIView(_ view: RemoteCanvasView, context: Context) {
        view.isAccessibilityElement = isSeen
        view.accessibilityElementsHidden = !isSeen
        view.touchMode = touchMode
        view.isEdgeScrollEnabled = scrollsAtEdges
        view.longPressDuration = longPressDuration
        // Moving the video changes the stage's layout revision, which must not happen while SwiftUI updates.
        // Do not compare with the applied value: an older callback may still be queued.
        view.scheduleKeyboardCoverage(obscuredBottom)
    }
}

/// A map of a window's video with the part that is visible. Two fingers always scroll the remote window; touching or
/// dragging the map moves the visible part. Only drawn here (so that UI tests find it and it shares the corners with
/// the statistics): the canvas takes the touches (`RemoteCanvasView.navigatorFrame`), so that a pinch with a finger over
/// the map still zooms.
private struct ViewportNavigatorView: View {
    let navigator: ViewportNavigator
    let canvas: RemoteCanvasView

    var body: some View {
        ZStack(alignment: .topLeading) {
            RoundedRectangle(cornerRadius: 4)
                .fill(.black.opacity(0.5))
                .overlay(RoundedRectangle(cornerRadius: 4).stroke(.white.opacity(0.6), lineWidth: 1))
            Rectangle()
                .fill(.white.opacity(0.25))
                .overlay(Rectangle().stroke(.white, lineWidth: 2))
                .frame(width: navigator.visibleFrame.width, height: navigator.visibleFrame.height)
                .offset(x: navigator.visibleFrame.minX, y: navigator.visibleFrame.minY)
        }
        .frame(width: navigator.size.width, height: navigator.size.height)
        .clipShape(RoundedRectangle(cornerRadius: 4))
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frame in
            canvas.navigatorFrame = canvas.convert(frame, from: nil)
        }
        // A faded map keeps its place: touches there reach the remote window and do not bring it back.
        .onDisappear { if canvas.navigator == nil { canvas.navigatorFrame = nil } }
        .allowsHitTesting(false)
        .accessibilityElement(children: .ignore)
        .accessibilityIdentifier("ViewportNavigator")
        .accessibilityLabel(L10n.text("Visible Area"))
        .accessibilityValue(position)
    }

    /// Where the visible part's top-left corner is, as percentages of the video (UI tests read it).
    private var position: String {
        String(format: "%.0f, %.0f", navigator.visibleFrame.minX / navigator.size.width * 100,
               navigator.visibleFrame.minY / navigator.size.height * 100)
    }
}

/// One of a remote window's title bar buttons, drawn at the window's scale with a touch-sized target. A long press, if
/// it has an action for one, replaces the tap: `Button` would also run its action when the finger lifts.
private struct WindowButton: View {
    enum Kind {
        case close, minimize, zoom
    }

    let kind: Kind
    let scale: CGFloat
    /// The part of the touch target (in its own coordinates) that takes touches: only what is on the stage, since a
    /// button the video scrolled behind the bar would otherwise still take the bar's taps (`SurfaceStack.clipped()`
    /// does not clip hit testing).
    var tappableRegion: CGRect?
    /// Close: whether it closes the window on the remote Mac rather than only here.
    var closesOnRemote = true
    /// A clear button of this size over a close button that is in the video (a Windows window's), instead of a drawn one.
    var clearSize: CGSize?
    var onLongPress: (() -> Void)?
    let action: () -> Void
    @State private var didLongPress = false
    @State private var longPresses = 0

    var body: some View {
        Button {
            if didLongPress { didLongPress = false } else { action() }
        } label: {
            face
        }
        .buttonStyle(.plain)
        .simultaneousGesture(LongPressGesture(minimumDuration: 0.5)
            .onChanged { _ in didLongPress = false }
            .onEnded { _ in
                guard let onLongPress else { return }
                didLongPress = true
                longPresses += 1
                onLongPress()
            }, including: onLongPress == nil ? .subviews : .all)
        .sensoryFeedback(.impact, trigger: longPresses)
        .accessibilityLabel(title)
        .accessibilityHint(onLongPress == nil || closesOnRemote ? "" : L10n.text("Touch and hold to close on the remote machine."))
        .accessibilityActions {
            if let onLongPress { Button(L10n.text("Close on Remote Machine"), action: onLongPress) }
        }
        .accessibilityIdentifier("WindowButton.\(kind)")
    }

    /// The touch target: touch-sized, but no wider than the gap to the next button.
    static func targetSize(scale: CGFloat) -> CGSize {
        let diameter = max(16 * scale, 10)
        return CGSize(width: max(diameter, 23 * scale), height: max(diameter, 30))
    }

    @ViewBuilder
    private var face: some View {
        if let clearSize {
            Color.clear
                .frame(width: clearSize.width, height: clearSize.height)
                .contentShape(Path(tappableRegion ?? CGRect(origin: .zero, size: clearSize)))
        } else {
            drawnFace
        }
    }

    private var drawnFace: some View {
        let diameter = max(16 * scale, 10)
        let target = Self.targetSize(scale: scale)
        return ZStack {
            Circle()
                .fill(color)
                .overlay(Circle().strokeBorder(.black.opacity(0.2), lineWidth: 0.5))
            Image(systemName: symbol)
                .font(.system(size: diameter * 0.55, weight: .bold))
                .foregroundStyle(.black.opacity(0.5))
        }
        .frame(width: diameter, height: diameter)
        .frame(width: target.width, height: target.height)
        .contentShape(Path(tappableRegion ?? CGRect(origin: .zero, size: target)))
    }

    private var color: Color {
        switch kind {
        case .close: Color(red: 1, green: 0.37, blue: 0.34)
        case .minimize: Color(red: 1, green: 0.74, blue: 0.18)
        case .zoom: Color(red: 0.16, green: 0.78, blue: 0.25)
        }
    }

    private var symbol: String {
        switch kind {
        case .close: "xmark"
        case .minimize: "minus"
        case .zoom: "arrow.up.left.and.arrow.down.right"
        }
    }

    private var title: String {
        switch kind {
        case .close: closesOnRemote ? L10n.text("Close on Remote Machine") : L10n.text("Stop Viewing Window")
        case .minimize: L10n.text("Minimize on Remote Machine")
        case .zoom: L10n.text("Switch Window Size")
        }
    }
}

