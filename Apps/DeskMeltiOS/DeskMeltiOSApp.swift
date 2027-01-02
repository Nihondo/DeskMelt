import DMClient
import DMClientUI
import DMGamepad
import DMInput
import DMLocalization
import DMProtocol
import DMTheme
import DMTransport
import OSLog
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// The app runs with the UIKit life cycle (the views are SwiftUI) so that it owns the iPad's menu bar: in a SwiftUI
/// app the menu bar comes from `.commands`, which keeps DeskMelt's File, Edit, View, Window and Help menus, puts other
/// menus between them and drops menus whose shortcuts clash with the system's (2026-10-27).
@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    let stage: WindowStage
    let manager: ConnectionManager
    let menuModel: StageMenuModel
    let pictureInPicture: StagePictureInPicture
    let pairingPrompt = PairingLinkPrompt()
    private var isAppInBackground = false
    /// The app is coming back from the background: Picture in Picture ends once the app is active (`didBecomeActive`).
    private var endsPictureInPicture = false
    /// Background time asked for while the app is away (I-54): iOS resets the sockets of a suspended app, so without it a
    /// short visit to another app always dropped the connections (`Connection reset by peer` on the server).
    private var backgroundTask: UIBackgroundTaskIdentifier = .invalid

    override init() {
        // An iPhone screen is too small for most Mac windows: scale them down instead of shrinking them.
        ClientSettings.registerDeviceDefaults(isPhone: UIDevice.current.userInterfaceIdiom == .phone)
        // Without a hardware keyboard (iPhone), keys only come from the software keyboard, which needs a text field.
        let settings: ClientSettings
        let servers: SavedServerStore
        #if DEBUG
        if DemoWindow.isRequested, let defaults = UserDefaults(suiteName: "com.dmng.deskmelt.UITests") {
            // Device UI tests must not reset the user's presets or settings when the demo starts.
            ClientSettings.registerDeviceDefaults(isPhone: UIDevice.current.userInterfaceIdiom == .phone, defaults: defaults)
            settings = ClientSettings(defaults: defaults)
            // The key remapping rules of a UI test, none unless it brings them (the suite keeps what a test set, and the
            // argument domain would read the JSON as a property list).
            let arguments = ProcessInfo.processInfo.arguments
            if let index = arguments.firstIndex(of: "-DMKeyRemapJSON"), index + 1 < arguments.count {
                settings.keyRemap = KeyRemapSet(json: arguments[index + 1])
            } else {
                settings.keyRemap = KeyRemapSet()
            }
            // A demo must not auto-connect to or rewrite the user's saved servers.
            let serverDefaults = UserDefaults(suiteName: "com.dmng.deskmelt.UITests.Servers.\(UUID().uuidString)")!
            servers = SavedServerStore(defaults: serverDefaults)
        } else {
            settings = .shared
            servers = .shared
        }
        #else
        settings = .shared
        servers = .shared
        #endif
        // A hardware keyboard types with this device's input method (text mode) when the setting says so; an iPhone starts that way.
        stage = WindowStage(keyInputMode: settings.usesLocalInputMethod ? .text : .keys, settings: settings)
        // The demo and the UI tests must not write into the user's caches.
        #if DEBUG
        let iconCache = DemoWindow.isRequested ? nil : AppIconCache()
        #else
        let iconCache = AppIconCache()
        #endif
        pictureInPicture = StagePictureInPicture(stage: stage)
        let manager = ConnectionManager(platform: IOSClientPlatform(stage: stage, settings: settings), settings: settings,
                                        servers: servers, iconCache: iconCache)
        self.manager = manager
        menuModel = StageMenuModel(stage: stage, settings: settings, pictureInPicture: pictureInPicture) { [weak manager] in manager?.connection(hostKey: $0) }
        // The tutorial first (G-76): "Identify Keyboard" waits until no sheet is up.
        if OnboardingRule.showsWelcome(showsWelcomeOnLaunch: settings.showsWelcomeOnLaunch, isSuppressed: OnboardingRule.isSuppressedOnThisDevice) {
            menuModel.sheet = .welcome
        }
        super.init()
        RemoteNotificationPresenter.shared.install(manager: manager)
        stage.menus.onMenusChanged = { UIMenuSystem.main.setNeedsRebuild() }
        stage.onClientMenusChanged = { [weak self] in
            self?.menuModel.stageDidChange()
            self?.pictureInPicture.stageDidChange()
            UIMenuSystem.main.setNeedsRebuild()
        }
        pictureInPicture.onChange = { [weak self] in self?.applyVisibility() }
        followStartOnLeave()
        #if DEBUG
        PictureInPictureProbe.start(stage: stage, pictureInPicture: pictureInPicture)
        #endif
        #if DEBUG
        if DemoWindow.isRequested {
            DemoWindow.present(on: stage, settings: settings)
            DemoInputLog.shared.note("demo saved servers \(servers.servers.count)")
            if DemoServer.isRequested {
                DemoServer.shared.start { [weak manager] port in manager?.connect(host: "127.0.0.1", port: port, pairingCode: "DEMO") }
            }
            if ProcessInfo.processInfo.arguments.contains("-DMStageMenuProbe") {
                DemoInputLog.shared.note(menuModel.runNativeCommandProbe() ? "client menu probe passed" : "client menu probe FAILED")
            }
            if ProcessInfo.processInfo.arguments.contains("-DMTouchModeProbe") {
                Task { @MainActor in
                    let passed = await RemotePointerInput.runTouchModeChangeProbe()
                    DemoInputLog.shared.note(passed ? "touch mode probe passed" : "touch mode probe FAILED")
                }
            }
            if ProcessInfo.processInfo.arguments.contains("-DMFeedbackProbe") {
                Task { @MainActor in
                    let passed = await RemotePointerInput.runFeedbackProbe()
                    DemoInputLog.shared.note(passed ? "feedback probe passed" : "feedback probe FAILED")
                }
            }
            if ProcessInfo.processInfo.arguments.contains("-DMViewProbe") {
                Task { @MainActor in
                    let passed = await RemoteCanvasView.runViewProbe()
                    DemoInputLog.shared.note(passed ? "view probe passed" : "view probe FAILED")
                }
            }
            if ProcessInfo.processInfo.arguments.contains("-DMEdgeScrollProbe") {
                Task { @MainActor in
                    let passed = await RemotePointerInput.runEdgeScrollProbe()
                    DemoInputLog.shared.note(passed ? "edge scroll probe passed" : "edge scroll probe FAILED")
                }
            }
            if ProcessInfo.processInfo.arguments.contains("-DMWindowPictureProbe") {
                Task { @MainActor in
                    do {
                        try await WindowPictureProbe.run(menuModel)
                        DemoInputLog.shared.note("window picture probe passed")
                    } catch { DemoInputLog.shared.note("window picture probe FAILED: \(error)") }
                }
            }
            if ProcessInfo.processInfo.arguments.contains("-DMFileTransferProbe") {
                Task { @MainActor in
                    do {
                        try await FileTransferProbe.run(menuModel)
                        DemoInputLog.shared.note("file transfer probe passed")
                    } catch { DemoInputLog.shared.note("file transfer probe FAILED: \(error)") }
                }
            }
        }
        #endif
    }

    func application(_ application: UIApplication, configurationForConnecting connectingSceneSession: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: connectingSceneSession.role)
        configuration.delegateClass = SceneDelegate.self
        return configuration
    }

    // MARK: Menu bar

    /// When each menu was last asked for its state while shown (`RemoteMenuBar.validate`); cleared when the menus are rebuilt.
    private var refreshedMenus: [[MenuPathElement]: Date] = [:]
    /// Asks for the state of the Edit menu after the user's input, so that Copy and Cut are right when it is opened (I-41).
    let menuStateRefresher = RemoteMenuStateRefresher()

    override func buildMenu(with builder: any UIMenuBuilder) {
        super.buildMenu(with: builder)
        guard builder.system == .main else { return }
        refreshedMenus.removeAll()
        #if DEBUG
        DemoInputLog.shared.note("menu built")
        #endif
        let clientMenuID = UIMenu.Identifier("com.dmng.deskmelt.client-menu")
        #if DEBUG
        defer {
            if DemoWindow.isRequested, ProcessInfo.processInfo.arguments.contains("-DMClientMenuVisibilityProbe") {
                let client = builder.menu(for: clientMenuID) != nil
                let application = builder.menu(for: .application) != nil
                let remote = builder.menu(for: UIMenu.Identifier("com.dmng.deskmelt.remote-menu.0")) != nil
                DemoInputLog.shared.note("native menus client=\(client) application=\(application) remote=\(remote)")
            }
        }
        #endif
        builder.remove(menu: clientMenuID)
        // Not behind the server's widgets either: their key commands would press the remote items (review 09b174a..aab214b).
        guard stage.isPresented, stage.current != nil, menuModel.sheet == nil, !menuModel.isFilePickerPresented,
              stage.widgetOverlayHostKey == nil else { return }
        RemoteMenuBar.build(builder, model: stage.menus)
        let snapshot = menuModel.snapshot()
        let menu = UIMenu(title: "DeskMelt", identifier: clientMenuID, children: menuModel.nativeElements(menuModel.entries(in: snapshot), snapshot: snapshot))
        let anchor = !stage.menus.menus.isEmpty
            ? UIMenu.Identifier("com.dmng.deskmelt.remote-menu.\(stage.menus.menus.count - 1)") : .application
        builder.insertSibling(menu, afterMenu: anchor)
    }

    override func validate(_ command: UICommand) {
        super.validate(command)
        if command.action == #selector(chooseClientMenuItem(_:)) {
            menuModel.validate(command)
            return
        }
        guard command.action == #selector(chooseRemoteMenuItem(_:)) else { return }
        guard stage.isPresented, !keepsRemoteMenusFromKeys else { command.attributes.insert(.disabled); return }
        RemoteMenuBar.validate(command, model: stage.menus, refreshed: &refreshedMenus)
    }

    /// The keys stay on this device (the server's widgets or a sheet over the stage, I-62 / I-64): a remote item's key command,
    /// which UIKit performs for the press the window passes on, presses nothing either, also before the menu bar is rebuilt
    /// without the remote menus (review 09b174a..aab214b, Codex).
    private var keepsRemoteMenusFromKeys: Bool {
        stage.widgetOverlayHostKey != nil || stage.isSomethingPresented
    }

    @objc func chooseClientMenuItem(_ sender: UICommand) {
        menuModel.perform(sender)
    }

    /// A remote menu item chosen in the menu bar (`RemoteMenuBar`).
    @objc func chooseRemoteMenuItem(_ sender: UICommand) {
        guard stage.isPresented, !keepsRemoteMenusFromKeys else { return }
        // A key command UIKit performs for a chord the window has just sent to the remote machine (`StageWindow`): the key did
        // the job, and pressing the item as well would do it twice (I-41). A menu item tapped has no chord behind it.
        if let command = sender as? UIKeyCommand, let input = command.input,
           ForwardedChords.wasForwarded(input: input, modifierFlags: command.modifierFlags) {
            #if DEBUG
            keyLog.notice("menu key command left to the key that was sent: modifiers=\(command.modifierFlags.rawValue, privacy: .public)")
            #endif
            return
        }
        guard let path = RemoteMenuBar.path(from: sender.propertyList) else { return }
        #if DEBUG
        DemoInputLog.shared.note("menu bar " + path.map(\.title).joined(separator: " > "))
        #endif
        stage.menus.press(path)
        // The menu is closed now, so the state the command changed (a check mark, an enabled item) can be taken over by
        // revalidating (`IOSClientPlatform.updateMenus`); the remote app needs a moment to apply it.
        let menuPath = Array(path.dropLast())
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(500))
            guard let menus = self?.stage.menus else { return }
            menus.refresh(menuPath) { _ in menus.closeOpened() }
        }
    }

    func setAppInBackground(_ inBackground: Bool) {
        isAppInBackground = inBackground
        #if DEBUG
        PictureInPictureProbe.note("background=\(inBackground)")
        if DemoServer.isRequested { DemoServer.shared.appMoved(toBackground: inBackground) }
        #endif
        stage.isAppInBackground = inBackground
        applyVisibility()
        updateIdleTimer()
        if !inBackground { endsPictureInPicture = true }
    }

    /// Back in the app the stage shows the window itself. Asked for before the app is active, the system does not stop it. Only
    /// after the background: Picture in Picture started in the app stays when Control Center, say, comes and goes.
    func didBecomeActive() {
        guard endsPictureInPicture else { return }
        endsPictureInPicture = false
        pictureInPicture.stop()
    }

    /// What the app's place and Picture in Picture make of the streams, the sound and the background time. The scene and
    /// Picture in Picture report in either order; each report ends here. Picture in Picture keeps the app running by itself.
    private func applyVisibility() {
        let viewing = StageActivity.viewing(isAppInBackground: isAppInBackground, pictureInPicture: pictureInPicture.state)
        stage.viewing = viewing
        manager.setAppInBackground(viewing == .nothing)
        if isAppInBackground && !pictureInPicture.isActive { beginBackgroundTime() } else { endBackgroundTime() }
    }

    /// Leaving the app starts Picture in Picture when the setting says so, but not from a sheet, an alert or the widgets
    /// over the stage.
    private func followStartOnLeave() {
        pictureInPicture.startsOnLeave = withObservationTracking {
            menuModel.settings.startsPictureInPictureOnLeave && menuModel.sheet == nil && !menuModel.isFilePickerPresented
                && stage.widgetOverlayHostKey == nil && !stage.isStageSheetShown && pairingPrompt.pending == nil
                && menuModel.pictures.pending == nil && menuModel.pictures.error == nil
        } onChange: { [weak self] in
            Task { @MainActor in self?.followStartOnLeave() }
        }
    }

    /// Keeps the app running for the time iOS grants (about 30 s), so that the connections live through a short visit to
    /// another app. When it runs out the app is suspended and the connections drop as before; they reconnect on return.
    private func beginBackgroundTime() {
        // With no connection there is nothing to keep alive (review P3).
        let isConnecting = manager.connections.contains { connection in
            switch connection.state {
            case .connecting, .connected, .reconnecting: true
            case .failed, .closed: false
            }
        }
        guard backgroundTask == .invalid, isConnecting else { return }
        backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "DeskMelt connections") { [weak self] in
            MainActor.assumeIsolated { self?.endBackgroundTime() }
        }
    }

    private func endBackgroundTime() {
        guard backgroundTask != .invalid else { return }
        UIApplication.shared.endBackgroundTask(backgroundTask)
        backgroundTask = .invalid
    }

    func updateIdleTimer() {
        #if DEBUG
        if DemoWindow.isRequested { return }
        #endif
        UIApplication.shared.isIdleTimerDisabled = !isAppInBackground && stage.isShown
    }
}

@MainActor @Observable
final class PairingLinkPrompt {
    var pending: PairingLink?
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options connectionOptions: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene, let app = UIApplication.shared.delegate as? AppDelegate else { return }
        let window = StageWindow(windowScene: scene)
        window.stage = app.stage
        window.onInputActivity = { [weak app] in
            guard let app else { return }
            app.menuStateRefresher.noteInput(model: app.stage.menus)
        }
        let root = RootHostingController(rootView: RootView(
            manager: app.manager,
            stage: app.stage,
            menuModel: app.menuModel,
            pairingPrompt: app.pairingPrompt,
            onStageVisibilityChange: { [weak app] in app?.updateIdleTimer() }
        ))
        root.stage = app.stage
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        handleURLContexts(connectionOptions.urlContexts, on: app)
    }

    func scene(_ scene: UIScene, openURLContexts URLContexts: Set<UIOpenURLContext>) {
        guard let app = UIApplication.shared.delegate as? AppDelegate else { return }
        handleURLContexts(URLContexts, on: app)
    }

    private func handleURLContexts(_ contexts: Set<UIOpenURLContext>, on app: AppDelegate) {
        for context in contexts {
            if let link = PairingLink(context.url.absoluteString) {
                app.pairingPrompt.pending = link
                break
            }
        }
    }

    /// After a longer absence than the background time the connection dropped; reconnect without waiting for the next attempt.
    func sceneWillEnterForeground(_ scene: UIScene) {
        let delegate = UIApplication.shared.delegate as? AppDelegate
        // First, so that the sound a server starts right after reconnecting finds the audio ready.
        delegate?.setAppInBackground(false)
        delegate?.manager.reconnectNow()
    }

    /// Nothing of the remote windows is watched now: the servers stop sending frames until the app is back.
    func sceneDidEnterBackground(_ scene: UIScene) {
        (UIApplication.shared.delegate as? AppDelegate)?.setAppInBackground(true)
    }

    /// Game controllers say nothing while the app is not active (Split View, Control Center), so a button let go
    /// meanwhile would stay down on the remote machine: everything is let go, and read again when it is back.
    func sceneWillResignActive(_ scene: UIScene) {
        GamepadMonitor.shared.suspend()
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        GamepadMonitor.shared.resume()
        (UIApplication.shared.delegate as? AppDelegate)?.didBecomeActive()
    }
}

/// The window of the scene. While the stage shows a remote window in keys mode it sends the keys of a hardware keyboard to
/// the remote machine itself, before UIKit looks at its key commands (I-41). The remote app's menu items sit in the menu
/// bar as key commands, shown with their shortcuts; a command shown disabled on a stale state swallowed the press (the
/// first ⌘C after a selection was lost) and the key never reached `RemoteVideoView.pressesBegan`. The shortcut shown is
/// now only a hint: the key goes first, and `AppDelegate.chooseRemoteMenuItem` leaves a key command alone that UIKit
/// performs for a chord that was sent. Where the menu bar is opened, the state of the items is still asked for
/// (`RemoteMenuBar.validate`), which keeps the grey right.
final class StageWindow: UIWindow {
    weak var stage: WindowStage?
    /// The field of the text bar, while the stage is in text mode.
    weak var remoteTextField: RemoteTextField?
    /// The keys whose press the field got from this window (`handsToTextField`), for their release.
    private var keysHandedToTextField: Set<UIKeyboardHIDUsage> = []
    /// The keys whose release the field got from this window in the event that UIKit is delivering.
    private var releasesHandedToTextField: Set<UIKeyboardHIDUsage> = []

    /// Whether this window sends the hardware keys to `video`: the stage shows a window in keys mode, nothing is presented
    /// over it and `video` holds the keys.
    func sendsKeys(to video: RemoteVideoView) -> Bool {
        guard let stage, stage.isPresented, stage.keyInputMode == .keys, !stage.isKeyboardIdentificationShown,
              stage.widgetOverlayHostKey == nil, !isSomethingPresented else { return false }
        return stage.keySurface?.canvas.videoView === video && video.isFirstResponder
    }

    /// A sheet, a popover, an alert or a picker is up over the stage (the widget picker, the settings, the window switcher …).
    /// The keys stay on this device meanwhile: the video view stays first responder under one without a text field, and
    /// its keys used to reach the remote window (I-64).
    var isSomethingPresented: Bool {
        rootViewController?.presentedViewController != nil
    }

    /// Called for each touch, click or key press while the stage shows a remote window (`RemoteMenuStateRefresher`).
    var onInputActivity: (() -> Void)?

    override func sendEvent(_ event: UIEvent) {
        if event.type == .touches || event.type == .presses, let stage, stage.isPresented { onInputActivity?() }
        if let pressesEvent = event as? UIPressesEvent {
            // Pressed again: the release of its last press never came here.
            keysHandedToTextField.subtract(pressesEvent.allPresses.filter { $0.phase == .began }.compactMap { $0.key?.keyCode })
        }
        if let pressesEvent = event as? UIPressesEvent, let video = stage?.keySurface?.canvas.videoView, sendsKeys(to: video) {
            let began = Set(pressesEvent.allPresses.filter { $0.phase == .began })
            let finished = Set(pressesEvent.allPresses.filter { $0.phase == .ended || $0.phase == .cancelled })
            #if DEBUG
            logChords(began, phase: "began")
            logChords(finished, phase: "ended")
            #endif
            if !began.isEmpty { _ = video.keyboard.pressesBegan(began) }
            if !finished.isEmpty { _ = video.keyboard.pressesEnded(finished) }
        } else if let pressesEvent = event as? UIPressesEvent, handsToTextField(pressesEvent) {
            return
        }
        super.sendEvent(event)
        releasesHandedToTextField.removeAll()
    }

    /// Whether the field got this press from the window: another responder leaves it alone when UIKit delivers it too.
    func isHandedToTextField(_ press: UIPress) -> Bool {
        press.key.map { keysHandedToTextField.contains($0.keyCode) || releasesHandedToTextField.contains($0.keyCode) } ?? false
    }

    /// In text mode the first hardware key can find the field without the keys (`RemoteTextField.takeKeysForHardwareKey`). UIKit has
    /// chosen the responder of that press by then (and of a key pressed with a modifier that is still down), so a press meant for
    /// another responder, and its release, go to the field from here. One event can hold presses and releases of several keys.
    /// Returns whether nothing else is in it.
    private func handsToTextField(_ event: UIPressesEvent) -> Bool {
        guard let field = remoteTextField else { return false }
        let began = event.allPresses.filter { $0.phase == .began }
        let finished = event.allPresses.filter { $0.phase == .ended || $0.phase == .cancelled }
        let releases = finished.filter(isHandedToTextField)
        let releasedKeys = releases.compactMap { $0.key?.keyCode }
        var strays = began.filter { $0.responder !== field && field.canBeHanded($0) }
        if !strays.isEmpty, !field.takeKeysForHardwareKey() { strays = [] }
        if !releases.isEmpty {
            keysHandedToTextField.subtract(releasedKeys)
            field.pressesEnded(releases, with: event)
        }
        if !strays.isEmpty {
            keysHandedToTextField.formUnion(strays.compactMap { $0.key?.keyCode })
            field.pressesBegan(strays, with: event)
        }
        guard !releases.isEmpty || !strays.isEmpty else { return false }
        if releases.count + strays.count == began.count + finished.count { return true }
        releasesHandedToTextField = Set(releasedKeys)
        return false
    }

    #if DEBUG
    /// Shortcuts only (a modifier held with a key) and the modifier keys themselves: what is typed never reaches the log.
    private func logChords(_ presses: Set<UIPress>, phase: String) {
        for press in presses {
            guard let key = press.key else { continue }
            let isModifier = [UIKeyboardHIDUsage.keyboardLeftGUI, .keyboardRightGUI, .keyboardLeftControl, .keyboardRightControl,
                              .keyboardLeftAlt, .keyboardRightAlt].contains(key.keyCode)
            let chord = key.modifierFlags.intersection([.command, .control, .alternate]).isEmpty == false
            guard isModifier || chord else { continue }
            keyLog.notice("window press \(phase, privacy: .public) modifiers=\(key.modifierFlags.rawValue, privacy: .public) modifierKey=\(isModifier, privacy: .public)")
        }
    }
    #endif
}

#if DEBUG
private let keyLog = Logger(subsystem: "com.dmng.deskmelt", category: "keys")
#endif

/// The root of the window. The keys of a hardware keyboard go to the focus system's focused item when there is one, so
/// while the stage shows a window in keys mode the focus update is pointed at that window's video, and not at the
/// server list that stays under the stage (I-01: a cell of it was focused and took the keys).
final class RootHostingController: UIHostingController<RootView> {
    weak var stage: WindowStage?

    override var preferredFocusEnvironments: [any UIFocusEnvironment] {
        if let stage, stage.isPresented, stage.keyInputMode == .keys, let video = stage.keySurface?.canvas.videoView {
            return [video]
        }
        return super.preferredFocusEnvironments
    }
}

/// The server list, or the stage with a remote window while one is shown.
struct RootView: View {
    let manager: ConnectionManager
    let stage: WindowStage
    let menuModel: StageMenuModel
    let pairingPrompt: PairingLinkPrompt
    let onStageVisibilityChange: () -> Void

    var body: some View {
        ZStack {
            MainView(manager: manager, peerProvider: nil)
                .environment(\.qrScanner, QRScanner.forThisDevice)
                // The settings gear (and the way back to the stage) are in the main screen's toolbar, beside the search field.
                .environment(\.openClientSettings, { menuModel.sheet = .settings })
                .environment(\.mainToolbarExtra, stage.surfaces.isEmpty ? nil : AnyView(stageButton))
                .environment(\.isMainScreenCovered, stage.isShown)
                .environment(\.startControlsOnly, { stage.enterControlsOnly($0) })
                .environment(\.allowsMainScreenHints, !stage.isPresented && menuModel.sheet == nil && !OnboardingRule.isSuppressedOnThisDevice)
            if stage.isShown {
                StageView(manager: manager, stage: stage, menuModel: menuModel)
                    .transition(.move(edge: .bottom))
            }
        }
        .animation(DeskMeltTheme.animation, value: stage.isPresented)
        #if DEBUG
        .overlay(alignment: .top) { DemoInputLogView() }
        #endif
        .overlay {
            if menuModel.pictures.pending != nil {
                VStack(spacing: 12) {
                    ProgressView(L10n.text("Taking Window Picture…"))
                    Button(L10n.text("Cancel")) { menuModel.pictures.cancel() }
                        .accessibilityIdentifier("CancelWindowPicture")
                }
                .padding(24).background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16))
            }
        }
        .alert(L10n.text("The window picture could not be taken."),
               isPresented: Binding(get: { menuModel.pictures.error != nil }, set: { if !$0 { menuModel.pictures.error = nil } })) {
            Button(L10n.text("OK")) { menuModel.pictures.error = nil }
        } message: { Text(menuModel.pictures.error ?? "") }
        .alert(L10n.text("Add this server?"),
               isPresented: Binding(get: { pairingPrompt.pending != nil }, set: { if !$0 { pairingPrompt.pending = nil } }),
               presenting: pairingPrompt.pending) { link in
            Button(L10n.text("Cancel"), role: .cancel) { pairingPrompt.pending = nil }
            Button(L10n.text("Connect")) {
                pairingPrompt.pending = nil
                manager.connect(host: link.host, port: link.port, pairingCode: link.code)
            }
        } message: { link in
            if let name = link.name, !name.isEmpty {
                Text(L10n.text("A link asks DeskMelt to connect to \(name) at \(link.host) (port \(String(link.port))). Only continue if you made this link yourself, for example by scanning your own server's QR code."))
            } else {
                Text(L10n.text("A link asks DeskMelt to connect to \(link.host) (port \(String(link.port))). Only continue if you made this link yourself, for example by scanning your own server's QR code."))
            }
        }
        .onChange(of: stage.isShown, initial: true) { _, _ in
            onStageVisibilityChange()
        }
        // "Identify Keyboard" comes up by itself at the first key of a keyboard that was never asked about, once nothing else is
        // up (I-47; at the first key since I-59). A key typed into a sheet does not ask (`requestKeyboardIdentificationIfNeeded`);
        // one that came up meanwhile (a child view's) drops the request, and the next key asks again.
        .onChange(of: stage.wantsKeyboardIdentification && menuModel.sheet == nil && !menuModel.isFilePickerPresented, initial: true) { _, isReady in
            guard isReady else { return }
            stage.wantsKeyboardIdentification = false
            guard stage.isKeyboardIdentificationNeeded, !stage.isSomethingPresented else { return }
            menuModel.sheet = .keyboardIdentification
        }
        .onChange(of: menuModel.sheet?.id, initial: true) { _, id in
            stage.isKeyboardIdentificationShown = id == "keyboardIdentification"
        }
        .sheet(item: Binding(get: { menuModel.sheet }, set: { menuModel.sheet = $0 }),
               onDismiss: {
                   menuModel.pictures.finishPresentation()
                   // The sheet took the keys; the video takes them back (a window in keys mode).
                   stage.keySurface?.keyInputModeChanged()
               }) { sheet in
            switch sheet {
            case .welcome:
                WelcomeView(style: .stage, showsAgainAtLaunch: manager.settings.showsWelcomeOnLaunch) {
                    // After this sheet has gone: the main screen presents "Add Server…" as a sheet of its own.
                    stage.isPresented = false
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { OnboardingCenter.shared.requestAddServer() }
                } onClose: { showsAgain in
                    manager.settings.showsWelcomeOnLaunch = showsAgain
                    menuModel.sheet = nil
                }
                .interactiveDismissDisabled()
            case .shortcuts:
                ShortcutSheetView(sections: ShortcutSheetSection.stageGestures) { menuModel.sheet = nil }
            case .settings:
                ClientSettingsView(manager: manager)
                    .environment(\.appControlsLive, { stage.appControlsLive($0) })
                    .environment(\.showWelcome, { menuModel.sheet = .welcome })
                    .environment(\.keyCapture, iosKeyCaptureProvider(stage: stage))
                    .environment(\.keyboardIdentificationCapture, iosKeyboardIdentificationCaptureProvider())
            case .presets:
                NavigationStack {
                    KeyPaletteSettingsView(settings: manager.settings)
                        .toolbar { ToolbarItem(placement: .confirmationAction) { Button(L10n.text("Done")) { menuModel.sheet = nil } } }
                }
            case .app(let key, let name):
                NavigationStack {
                    AppInteractionSettingsView(model: menuModel, appKey: key, appName: name)
                        .environment(\.appControlsLive, { stage.appControlsLive($0) })
                        .toolbar { ToolbarItem(placement: .confirmationAction) { Button(L10n.text("Done")) { menuModel.sheet = nil } } }
                }
            case .picture(let picture):
                WindowPictureView(picture: picture) { menuModel.sheet = nil }
            case .widgets(let hostKey):
                if let connection = manager.connection(hostKey: hostKey) {
                    WidgetPickerView(connection: connection) { menuModel.finishChoosingWidgets(hostKey: hostKey) }
                }
            case .keyboardIdentification:
                // A keyboard that was never asked about (I-47): closing the sheet without a result skips it for good.
                NavigationStack {
                    KeyboardIdentificationView(trigger: .automatic) { record in
                        // Closed without a result: skipped, but never over a result that was found meanwhile.
                        manager.settings.identifiedKeyboard = record ?? manager.settings.identifiedKeyboard ?? .skipped
                        menuModel.sheet = nil
                    }
                }
                .environment(\.keyboardIdentificationCapture, iosKeyboardIdentificationCaptureProvider())
            }
        }
        .fileImporter(
            isPresented: Binding(get: { menuModel.isFilePickerPresented },
                                 set: { menuModel.isFilePickerPresented = $0 }),
            allowedContentTypes: [.item, .folder],
            allowsMultipleSelection: true
        ) { result in
            menuModel.handleFilePickerResult(result)
        }
    }

    /// The way back to the stage while windows are open (beside the settings gear).
    private var stageButton: some View {
        Button {
            stage.present()
        } label: {
            Label(L10n.text("Windows (\(stage.surfaces.count))"), systemImage: "macwindow.on.rectangle")
        }
    }

}
