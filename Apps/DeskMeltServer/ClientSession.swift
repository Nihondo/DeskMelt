import DMFileTransfer
import DMInput
import DMLocalization
import DMProtocol
import DMTransport
import DMVideo
import Foundation
import Network
import os
import Synchronization
@preconcurrency import ScreenCaptureKit

/// One connected client. State is confined to the connection's queue.
final class ClientSession: @unchecked Sendable {
    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "session")
    /// Identifies this run of the server: clients do not reopen windows by ID after it changes.
    private static let instanceID = UUID()
    /// The running build and the time this process started (read once, at first use, which is the first client).
    private static let build: ServerBuild = {
        let info = Bundle.main.infoDictionary
        let version = info?["CFBundleShortVersionString"] as? String ?? "?"
        let number = info?["CFBundleVersion"] as? String
        let attributes = Bundle.main.executableURL.flatMap { try? FileManager.default.attributesOfItem(atPath: $0.path) }
        return ServerBuild(appVersion: number.map { "\(version) (\($0))" } ?? version,
                           executableSize: (attributes?[.size] as? NSNumber)?.uint64Value,
                           executableModifiedAt: (attributes?[.modificationDate] as? Date)?.timeIntervalSince1970,
                           startedAt: processStart.timeIntervalSince1970)
    }()
    private static let processStart: Date = {
        var info = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.stride
        var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
        guard sysctl(&mib, UInt32(mib.count), &info, &size, nil, 0) == 0, info.kp_proc.p_starttime.tv_sec != 0 else { return Date() }
        return Date(timeIntervalSince1970: TimeInterval(info.kp_proc.p_starttime.tv_sec) + TimeInterval(info.kp_proc.p_starttime.tv_usec) / 1_000_000)
    }()

    let id = UUID()
    private let connection: MessageConnection
    private let config: ServerInstanceConfig
    private let onClose: @Sendable (UUID) -> Void
    /// Called once the hello has passed: only authenticated clients count as connected (sleep prevention, the panel),
    /// as on the Windows server (`has_authenticated_clients`).
    private let onAuthenticated: @Sendable (UUID) -> Void
    private var isAuthenticated = false
    /// The hello passed the version and code checks and waits for the tailnet check. Messages a client sends right after
    /// its hello are kept meanwhile and handled in order once it is allowed, as on the Windows server, which checks the
    /// hello before it reads the next message (G-75 L1). At most `maxQueuedBeforeAuthentication` are kept.
    private var isAuthenticating = false
    /// The connection ended or was refused: an authorization that arrives later must not let it in (review R5).
    private var isFinished = false
    /// When the last message came (`ProcessInfo.systemUptime`): a connection silent for longer than `ServerSilence.limit` is
    /// closed (G-81). Confined to the connection queue after `start()`.
    private var lastHeard = ProcessInfo.processInfo.systemUptime
    private var silenceTimer: DispatchSourceTimer?
    private var queuedBeforeAuthentication: [ControlMessage] = []
    private static let maxQueuedBeforeAuthentication = 64
    /// The largest picture the client's decoder takes, from its hello (G-59); every stream, dialogs included, fits into it.
    private var videoLimit: VideoSizeLimit?
    /// The hello and later polls share this per-client baseline, all on the connection queue.
    private var lastSentSessionState: RemoteSessionState?
    private var pipelines: [UInt32: StreamPipeline] = [:]
    /// Requested activity is owned by the connection queue, including while a new child is being prepared.
    private var streamActivities: [UInt32: StreamActivity] = [:]
    /// The streams whose capture has started (stream IDs are not reused): only they are heard, so the sound of a window
    /// still opening is not looked for ahead of its picture (G-79).
    private var startedStreamIDs: Set<UInt32> = []
    private var injector: InputInjector?
    private var nextStreamID: UInt32 = 1
    private var audioMode = AudioMode.off
    private var audio: AudioPipeline?
    private var lastUnlockAttempt = Date.distantPast
    /// The client asked for notifications (protocol 18). Read by the listener from the main actor.
    let forwardsNotifications = Mutex(false)
    /// File transfers, made at hello (protocol 16).
    private let fileEndpointBox = FileEndpointBox()
    /// Only this connection's pictures; the same request IDs can be in use by other clients.
    private var screenshotFiles: [UInt32: URL] = [:]
    private var pendingScreenshots: Set<UInt32> = []
    /// The drag a client is pulling files out of a window with (`DragCatcher` holds the remote side of it).
    private var activeDragOut: UInt32?
    /// Streams whose client keeps the caret in view (its software keyboard is up), the caret last sent for each, the
    /// streams with a check under way and those that got more input meanwhile.
    private var caretTrackedStreams: Set<UInt32> = []
    private var sentCarets: [UInt32: CaretLocator.Caret?] = [:]
    private var pendingCaretChecks: Set<UInt32> = []
    private var caretRechecks: Set<UInt32> = []
    /// Windows this session may open by itself (G-99): lookups under way, windows the client stopped viewing.
    private var autoOpen = AutoOpenBook()
    private let elementQueue = DispatchQueue(label: "DeskMelt.elements", qos: .userInteractive)
    private let elementStore = ElementTreeReader.SnapshotStore()
    /// The desktop widgets this client was given (G-102).
    private let widgetBook = WidgetBook()
    /// The listing of the widgets under way (`listWidgets`), which the next one waits for. Confined to the connection queue.
    private var widgetListing: Task<Void, Never>?

    /// "Headless Mode" (G-118): what this client and the others show and move.
    private let controls: ControlTargetBook
    /// The client takes `remotePointer` (`Hello.drawsRemotePointer`).
    private var drawsRemotePointer = false
    private var isControlsOnly = false
    /// The last `controlTarget` sent; the outer nil means none was.
    private var sentControlTarget: WindowInfo??
    /// Tells that no client shows a window, once that has lasted for `ControlTarget.goneTime`; nil while one does.
    private var targetGoneReport: DispatchWorkItem?
    /// The top-level stream the client last brought to its front or worked on.
    private var usedStreamID: UInt32?
    private var pointerReport = PointerReport()
    private var pointerTimer: DispatchSourceTimer?
    private var pointerRole = PointerRole.none
    /// One place at a time is on its way: while the connection is busy with video, older ones are left out.
    private var isPointerOnItsWay = false
    private var lastOwnPointerInput: TimeInterval?

    init(connection: NWConnection, config: ServerInstanceConfig, controls: ControlTargetBook = .shared,
         onAuthenticated: @escaping @Sendable (UUID) -> Void = { _ in },
         onClose: @escaping @Sendable (UUID) -> Void) {
        self.connection = MessageConnection(connection: connection, label: "DeskMelt.session")
        self.config = config
        self.controls = controls
        self.onAuthenticated = onAuthenticated
        self.onClose = onClose
    }

    func start() {
        Self.logger.info("client connected from \(String(describing: self.connection.remoteEndpoint), privacy: .public)")
        connection.start { [self] event in handle(event) }
        connection.queue.async { [self] in startSilenceWatch() }
    }

    /// Closes the connection once nothing has come from the client for longer than `ServerSilence.limit` (G-81): a client that
    /// left without a FIN would otherwise keep its session and the capture of its windows. Clients ping every second.
    private func startSilenceWatch() {
        guard !isFinished else { return }
        let timer = DispatchSource.makeTimerSource(queue: connection.queue)
        timer.schedule(deadline: .now() + ServerSilence.checkInterval, repeating: ServerSilence.checkInterval)
        timer.setEventHandler { [weak self] in self?.checkSilence() }
        silenceTimer = timer
        timer.resume()
    }

    private func checkSilence() {
        let silent = ProcessInfo.processInfo.systemUptime - lastHeard
        guard !isFinished, ServerSilence.isTooLong(silentFor: silent) else { return }
        Self.logger.notice("closing the connection: nothing came from the client for \(Int(silent)) s")
        connection.cancel()
    }

    func cancel() {
        connection.cancel()
    }

    /// Sends a message if the client has completed the hello.
    func sendIfAuthenticated(_ message: ControlMessage) {
        connection.queue.async { [self] in
            if isAuthenticated { send(message) }
        }
    }

    /// Sends a notification that appeared on this Mac if the client asked for them and the server allows it.
    func sendNotification(_ notification: RemoteNotification) {
        connection.queue.async { [self] in
            guard isAuthenticated, forwardsNotifications.withLock({ $0 }),
                  ServerSettings.current.withLock({ $0.forwardsNotifications }) else { return }
            send(.remoteNotification(notification))
        }
    }

    private func handle(_ event: MessageConnection.Event) {
        if case .message = event { lastHeard = ProcessInfo.processInfo.systemUptime }
        switch event {
        case .ready, .message(.video), .message(.audio):
            break
        case .message(.gamepad):
            // This server makes no virtual game controller (`capabilities(for:)` leaves `virtualGamepad` out), so no
            // client should send these; one that does, even before its hello, is ignored rather than disconnected.
            break
        case .message(.file(let packet)):
            fileEndpointBox.value?.receive(packet)
        case .message(.control(let message)):
            handle(message)
        case .closed(let reason):
            isFinished = true
            silenceTimer?.cancel()
            silenceTimer = nil
            isAuthenticated = false
            isAuthenticating = false
            queuedBeforeAuthentication.removeAll()
            Self.logger.info("client disconnected: \(reason ?? "closed", privacy: .public)")
            fileEndpointBox.value?.cancelAll()
            fileEndpointBox.value = nil // the endpoint's callbacks hold the box
            pendingScreenshots.removeAll()
            screenshotFiles.values.forEach { ScreenshotFile.remove($0) }
            screenshotFiles.removeAll()
            if activeDragOut != nil {
                activeDragOut = nil
                Task { @MainActor in DragCatcher.shared.cancel() }
            }
            controls.leave(id)
            targetGoneReport?.cancel()
            targetGoneReport = nil
            pointerTimer?.cancel()
            pointerTimer = nil
            pipelines.values.forEach { $0.stop() }
            pipelines.removeAll()
            streamActivities.removeAll()
            widgetListing?.cancel()
            widgetListing = nil
            OperationLedger.shared.forget(sessionID: id)
            elementStore.clearAll()
            injector?.stop()
            audio?.stop()
            audio = nil
            onClose(id)
        }
    }

    private func send(_ message: ControlMessage) {
        if case .sessionState(let state) = message {
            guard state != lastSentSessionState else { return }
            lastSentSessionState = state
        }
        connection.send(.control(message))
    }

    private func handle(_ message: ControlMessage) {
        // After a rejection the reason has been sent: a message still on its way must not add "hello expected" to it.
        guard !isFinished else { return }
        if case .hello(let hello) = message {
            handleHello(hello)
            return
        }
        guard isAuthenticated else {
            if isAuthenticating, queuedBeforeAuthentication.count < Self.maxQueuedBeforeAuthentication {
                queuedBeforeAuthentication.append(message)
            } else {
                reject("hello expected")
            }
            return
        }
        switch message {
        case .listWindows:
            perform { .windowList(try await WindowCatalog.list()) }
        case .setNotificationForwarding(let isEnabled):
            forwardsNotifications.withLock { $0 = isEnabled }
        case .openNotification(let id, let appID):
            perform {
                let isAllowed = ServerSettings.current.withLock { $0.forwardsNotifications }
                return .notificationOpened(id: id, windowID: isAllowed ? await NotificationWatcher.shared.open(id: id, appID: appID) : nil)
            }
        case .listApps:
            perform { .appList(await DockApps.list()) }
        case .launchApp(let bundleID):
            perform { .appLaunched(bundleID: bundleID, windowID: try await AppLauncher.launch(bundleID: bundleID)) }
        case .closeRemoteWindow(let windowID):
            perform {
                try await RemoteWindowActions.close(windowID: windowID)
                return .windowList(try await WindowCatalog.list())
            }
        case .quitApp(let bundleID):
            perform { [connection] in
                try await RemoteWindowActions.quit(bundleID: bundleID)
                connection.send(.control(.windowList(try await WindowCatalog.list())))
                return .appList(await DockApps.list())
            }
        case .listWidgets:
            // One listing after another: each is numbered and sent in the order it was asked for, so that a slow one
            // never answers after a newer one with a list the client would take as the latest (agy R7).
            let book = widgetBook, connection = connection, previous = widgetListing
            widgetListing = Task {
                // A cancellation (the connection closed) reaches the listings still waiting in front of this one too
                // (review 09b174a..aab214b, Codex R9 / agy R6).
                await withTaskCancellationHandler {
                    await previous?.value
                } onCancel: {
                    previous?.cancel()
                }
                guard !Task.isCancelled else { return }
                do {
                    let list = try await WidgetCatalog.list()
                    guard !Task.isCancelled else { return }
                    connection.send(.control(.widgetList(book.record(list))))
                } catch {
                    // Not the generic `.error`: the client takes that as the end of whatever it waits for, such as a
                    // window it asked to open (Codex R9). It asks for the list again once its wait for this one ends.
                    Self.logger.error("listing the widgets failed: \(error.localizedDescription, privacy: .public)")
                }
            }
        case .requestWidgetPictures(let request):
            let (generation, entries) = widgetBook.entries(for: request)
            perform { .widgetPictures(WidgetPictures(generation: generation, pictures: await WidgetCatalog.pictures(of: entries, scale: request.scale))) }
        case .requestThumbnail(let windowID, let maxPixelSize):
            let size = EncodingPolicy.thumbnailPixelSize(maxPixelSize)
            perform { .thumbnail(windowID: windowID, jpeg: try await WindowCatalog.thumbnail(of: windowID, maxPixelSize: size)) }
        case .openStream(let request):
            openStream(request)
        case .closeStream(let streamID):
            caretTrackedStreams.remove(streamID)
            sentCarets[streamID] = nil
            // The client stopped viewing the window: a click does not bring it back (G-99), a key or a menu item does.
            if let closed = removePipeline(streamID) { autoOpen.decline(closed.window.windowID) }
            injector?.streamEnded(streamID)
            // Dialogs opened for this window go with it.
            for (childID, child) in pipelines where child.parentStreamID == streamID {
                removePipeline(childID)
                injector?.streamEnded(childID)
            }
            updateAudioTarget()
        case .setAudio(let mode):
            setAudioMode(mode)
        case .unlockScreen(let password):
            unlockScreen(password: password)
        case .resizeWindow(let streamID, let size):
            pipelines[streamID]?.resize(to: size)
        case .setWindowMinimized(let streamID, let isMinimized):
            guard isMinimized || SessionMonitor.current(includesSystemDialog: false).acceptsInput else { break }
            pipelines[streamID]?.setMinimized(isMinimized)
        case .closeWindow(let streamID):
            pipelines[streamID]?.closeWindow()
        case .setCaretTracking(let streamID, let isEnabled):
            if isEnabled, let target = inputTarget(streamID), target.displayFrame == nil {
                caretTrackedStreams.insert(streamID)
                checkCaret(streamID, after: 0)
            } else {
                caretTrackedStreams.remove(streamID)
                sentCarets[streamID] = nil
            }
        case .clipboard(let content):
            Task { @MainActor in ServerClipboard.shared.apply(content) }
        case .setStreamPreferences(let streamID, let clientScale, let priority):
            pipelines[streamID]?.setPreferences(clientScale: clientScale, priority: priority)
            for child in pipelines.values where child.parentStreamID == streamID {
                child.setPreferences(clientScale: clientScale, priority: priority)
            }
        case .setStreamActivity(let streamID, let activity):
            setStreamActivity(streamID, activity: activity)
        case .requestKeyFrame(let streamID):
            pipelines[streamID]?.requestKeyFrame()
        case .frameAck(let streamID, let frameSequence):
            pipelines[streamID]?.acknowledge(frameSequence)
        case .setControlsOnly(let isEnabled):
            setControlsOnly(isEnabled)
        case .focusWindow(let streamID):
            noteChosen(streamID)
            // A display has no window to bring to the front and no menus of its own.
            guard let target = inputTarget(streamID), target.displayFrame == nil, let injector else { return }
            injector.focus(target)
            // Read after activation: enabled states depend on the frontmost window.
            injector.run { [connection] in
                let menus = MenuBarExtractor.menuBar(processID: target.processID)
                connection.send(.control(.menuBar(streamID: streamID, menus: menus)))
            }
        case .requestMenuBar(let streamID):
            guard let target = inputTarget(streamID), target.displayFrame == nil else { return }
            injector?.run { [connection] in
                let menus = MenuBarExtractor.menuBar(processID: target.processID)
                connection.send(.control(.menuBar(streamID: streamID, menus: menus)))
            }
        case .refreshMenu(let streamID, let path):
            guard !path.isEmpty, let target = inputTarget(streamID), target.displayFrame == nil else { return }
            injector?.run { [connection] in
                let items = MenuBarExtractor.items(processID: target.processID, path: path) ?? []
                connection.send(.control(.menuUpdated(streamID: streamID, path: path, items: items)))
            }
        case .pressMenuItem(let streamID, let path):
            guard let target = inputTarget(streamID), target.displayFrame == nil, let injector else { return }
            injector.focus(target)
            let recorder = operationRecorder(.key, streamID: streamID, target: target, isUnsettled: true)
            injector.run {
                let generation = recorder?()
                // A menu item that is not found any more (the menu changed) did nothing: it brings no window up (G-99).
                let didWork = MenuBarExtractor.press(processID: target.processID, path: path)
                if let generation { OperationLedger.shared.settle(processID: target.processID, generation: generation, didWork: didWork) }
            }
        case .requestAppIcon(let bundleID):
            perform { .appIcon(bundleID: bundleID, png: await AppIconProvider.png(bundleID: bundleID)) }
        case .setKeyboardType(let keyboardType):
            // Queued behind the input already sent, so the keys that follow are typed with the new layout (protocol 26).
            injector?.setKeyboardType(keyboardType)
        case .input(let streamID, let event):
            if let position = event.pointerPosition { notePointerInput(streamID, position: position) }
            if let target = inputTarget(streamID) {
                var beforePosting: (@Sendable () -> Void)?
                if let kind = UserOpenedWindowRule.operationKind(of: event),
                   let record = operationRecorder(kind, streamID: streamID, target: target) {
                    beforePosting = { _ = record() }
                }
                injector?.handle(event, for: target, beforePosting: beforePosting)
            } else {
                injector?.handleReleaseWithoutStream(event)
            }
            pipelines[streamID]?.noteInput()
            if caretTrackedStreams.contains(streamID), Self.mayMoveCaret(event) { checkCaret(streamID, after: 0.1) }
        case .ping(let clientTime):
            send(.pong(clientTime: clientTime, serverTime: HostClock.now()))
            // Recover a missed lock transition even if the main-run-loop monitor is delayed.
            send(.sessionState(SessionMonitor.current()))
        case .offerFiles, .fileOfferAnswer, .fileAck, .fileTransferEnded, .cancelFileTransfer:
            fileEndpointBox.value?.handle(message)
        case .probeDragOut(let streamID, let dragID, let position):
            probeDragOut(streamID: streamID, dragID: dragID, position: position)
        case .requestDragOut(let dragID):
            requestDragOut(dragID)
        case .requestScreenshot(let streamID, let requestID):
            takeScreenshot(streamID: streamID, requestID: requestID)
        case .endDragOut(let dragID):
            if activeDragOut == dragID {
                activeDragOut = nil
                Task { @MainActor in DragCatcher.shared.cancel() }
            }
        case .requestElements(let streamID, let requestID, let query):
            requestElements(streamID: streamID, requestID: requestID, query: query)
        case .performElementAction(let streamID, let requestID, let generation, let elementID, let action):
            performElementAction(streamID: streamID, requestID: requestID, generation: generation, elementID: elementID, action: action)
        case .requestLogs(let requestID, let query):
            requestLogs(requestID: requestID, query: query)
        case .hello, .helloAck, .error, .windowList, .thumbnail, .streamStarted, .streamEnded, .pong, .windowChanged, .beginWindowDrag, .serverStats, .cursor, .menuBar, .menuUpdated,
             .audioStarted, .audioEnded, .sessionState, .appIcon, .textCaret, .appList, .appLaunched, .dragOutOffer, .screenshotFailed,
             .remoteNotification, .notificationOpened, .windowOpenedByInput, .elementTree, .elementsFailed, .elementActionResult, .logs, .logsFailed,
             .widgetList, .widgetPictures,
             // Windows servers only.
             .setElevatedInput, .controlTarget, .remotePointer:
            break
        }
    }

    private func handleHello(_ hello: Hello) {
        // One hello per connection: another one while it is being checked or after it was let in is ignored, as the
        // Windows server does (a second one would replace the input injector and the file endpoint).
        guard !isAuthenticated, !isAuthenticating, !isFinished else {
            Self.logger.notice("hello ignored: \(self.isAuthenticated ? "already let in" : self.isAuthenticating ? "still being checked" : "connection ended", privacy: .public)")
            return
        }
        guard hello.protocolVersion == ProtocolVersion.current else {
            reject(hello.protocolVersion < ProtocolVersion.current
                ? L10n.text("This server needs a newer DeskMelt (protocol \(Int(hello.protocolVersion)), server \(Int(ProtocolVersion.current))). Quit DeskMelt on your device and open the updated app.")
                : L10n.text("DeskMelt Server on the remote machine is older than this app (protocol \(Int(ProtocolVersion.current)), app \(Int(hello.protocolVersion))). Update and restart DeskMelt Server."))
            return
        }
        let settings = ServerSettings.current.withLock { $0 }
        // Six digits are the code shown by "Pair with Code" (G-94); the pairing code has sixteen characters. Never log either.
        // The six digits are checked only after Tailscale's check (below): a peer it refuses must not use up the shown
        // code or count towards its lock. The check itself takes the code at once, so two clients cannot both pass.
        let isShortCode = OneTimePairingCode.isShortCode(hello.pairingCode)
        if !isShortCode {
            guard PairingCode.matches(hello.pairingCode, settings.pairingCode) else {
                Self.logger.notice("wrong pairing code from \(hello.deviceName, privacy: .public)")
                reject(L10n.text("The pairing code is incorrect. Copy it from the DeskMelt Server menu on the remote machine."))
                return
            }
        }
        let endpoint = connection.remoteEndpoint
        isAuthenticating = true
        Task { [self] in
            let decision = await TailnetAuthorizer.shared.check(endpoint)
            connection.queue.async { [self] in
                // The connection ended or was refused while the check ran (review R5).
                guard isAuthenticating, !isFinished else { return }
                isAuthenticating = false
                guard case .allowed = decision else {
                    queuedBeforeAuthentication.removeAll()
                    if case .refused(let reason) = decision {
                        Self.logger.notice("refused \(hello.deviceName, privacy: .public): \(reason, privacy: .public)")
                        reject(reason)
                    }
                    return
                }
                // The settings may have changed while Tailscale was asked (up to 5 s): the reply and the code check use
                // the ones of now, as the Windows server does (review 88e8c73..c31532d, agy R18).
                let settings = ServerSettings.current.withLock { $0 }
                if !isShortCode, !PairingCode.matches(hello.pairingCode, settings.pairingCode) {
                    Self.logger.notice("pairing code of \(hello.deviceName, privacy: .public) changed while it was checked")
                    queuedBeforeAuthentication.removeAll()
                    reject(L10n.text("The pairing code is incorrect. Copy it from the DeskMelt Server menu on the remote machine."))
                    return
                }
                if isShortCode {
                    let outcome = OneTimePairing.check(hello.pairingCode)
                    guard outcome == .accepted else {
                        Self.logger.notice("six-digit code from \(hello.deviceName, privacy: .public): \(outcome.rawValue, privacy: .public)")
                        queuedBeforeAuthentication.removeAll()
                        reject(OneTimePairing.refusal(for: outcome))
                        return
                    }
                }
                Self.logger.info("hello from \(hello.deviceName, privacy: .public) \(hello.appVersion, privacy: .public)")
                isAuthenticated = true
                onAuthenticated(id)
                videoLimit = VideoSizeLimit(width: hello.maxVideoWidth, height: hello.maxVideoHeight)
                injector = InputInjector(keyboardType: hello.keyboardType) { [connection] streamID in
                    connection.send(.control(.beginWindowDrag(streamID: streamID)))
                }
                fileEndpointBox.value = makeFileEndpoint()
                drawsRemotePointer = hello.drawsRemotePointer == true
                controls.join(id) { [weak self, connection] in connection.queue.async { self?.controlsChanged() } }
                send(.helloAck(HelloAck(serverID: config.serverID, serverName: settings.serverName,
                                        defaultEncoding: settings.encoding, supportedCodecs: VideoCodec.allCases,
                                        serverPlatform: .macOS, capabilities: Self.capabilities(for: settings),
                                        serverInstanceID: Self.instanceID, serverBuild: Self.build,
                                        pairingCode: isShortCode ? settings.pairingCode : nil,
                                        supportsControlsOnly: true)))
                if isShortCode {
                    Self.logger.notice("\(hello.deviceName, privacy: .public) paired with the six-digit code")
                    OneTimePairing.finish(deviceName: hello.deviceName)
                }
                send(.sessionState(SessionMonitor.current()))
                let queued = queuedBeforeAuthentication
                queuedBeforeAuthentication.removeAll()
                queued.forEach(handle)
            }
        }
    }

    // MARK: Headless Mode (G-118)

    private func setControlsOnly(_ isEnabled: Bool) {
        guard isEnabled != isControlsOnly else { return }
        isControlsOnly = isEnabled
        Self.logger.notice("controls only: \(isEnabled ? "on" : "off", privacy: .public)")
        sentControlTarget = nil
        targetGoneReport?.cancel()
        targetGoneReport = nil
        lastOwnPointerInput = nil
        if isEnabled { pointerReport.reset() }
        controls.setControlsOnly(session: id, isEnabled: isEnabled)
        controlsChanged()
    }

    /// The target or who moves the pointer changed: tells a client without a picture what the others show, and follows the
    /// pointer for a client that draws or continues it.
    private func controlsChanged() {
        guard isAuthenticated, !isFinished else { return }
        if isControlsOnly { tellControlTarget() }
        let role = drawsRemotePointer ? controls.pointerRole(of: id) : .none
        guard role != pointerRole else { return }
        pointerRole = role
        pointerTimer?.cancel()
        pointerTimer = nil
        if role != .none {
            // A display draws a moving pointer; a client without a picture only has to know where to go on from.
            let interval = role == .display ? 1.0 / 60 : 0.1
            let timer = DispatchSource.makeTimerSource(queue: connection.queue)
            timer.schedule(deadline: .now(), repeating: interval, leeway: .milliseconds(2))
            timer.setEventHandler { [weak self] in self?.reportPointer() }
            pointerTimer = timer
            timer.resume()
        } else {
            reportPointer()
        }
    }

    /// `isCertain`: that no client shows a window has lasted for `ControlTarget.goneTime`.
    private func tellControlTarget(isCertain: Bool = false) {
        let window = controls.targetWindow
        if window == nil, let sentControlTarget, sentControlTarget != nil, !isCertain {
            guard targetGoneReport == nil else { return }
            let report = DispatchWorkItem { [weak self] in
                guard let self, isControlsOnly, !isFinished else { return }
                tellControlTarget(isCertain: true)
            }
            targetGoneReport = report
            connection.queue.asyncAfter(deadline: .now() + ControlTarget<UUID>.goneTime, execute: report)
            return
        }
        // A window is shown again, or it has been told: the time starts anew when the next one goes.
        targetGoneReport?.cancel()
        targetGoneReport = nil
        guard sentControlTarget != .some(window) else { return }
        sentControlTarget = .some(window)
        send(.controlTarget(window: window))
    }

    private func reportPointer() {
        guard isAuthenticated, !isPointerOnItsWay else { return }
        // Where it is matters only to a client that is told.
        guard let location = pointerRole == .none ? .zero : CGEvent(source: nil)?.location else { return }
        let places = pipelines.values.filter { pointerRole == .controller || streamActivities[$0.streamID] == .active }
            .sorted { $0.streamID < $1.streamID }
            .map { PointerReport.Place(streamID: $0.streamID, frame: $0.window.frame, isDialog: $0.parentStreamID != nil) }
        let sinceOwnInput = lastOwnPointerInput.map { ProcessInfo.processInfo.systemUptime - $0 }
        let messages = pointerReport.messages(role: pointerRole, location: location, places: places, preferred: usedStreamID,
                                              sinceOwnInput: sinceOwnInput)
        guard let last = messages.last else { return }
        for message in messages.dropLast() { send(.remotePointer(streamID: message.streamID, position: message.position)) }
        isPointerOnItsWay = true
        connection.send(.control(.remotePointer(streamID: last.streamID, position: last.position))) { [weak self, connection] _ in
            connection.queue.async {
                guard let self else { return }
                self.isPointerOnItsWay = false
                // No timer looks again for a client that is to draw it no longer: the last place may still have been on its way.
                if self.pointerRole == .none { self.reportPointer() }
            }
        }
    }

    /// The client brought its window for the stream (or for the window of this dialog) to the front.
    private func noteChosen(_ streamID: UInt32) {
        guard let topID = pipelines[streamID].map({ $0.parentStreamID ?? streamID }), let top = pipelines[topID] else { return }
        usedStreamID = topID
        controls.choose(session: id, streamID: topID, window: top.window, isActive: isWatched(topID))
    }

    /// Whether the client watches the window of a top-level stream, or one of its children (a settings window it shows instead).
    private func isWatched(_ topID: UInt32) -> Bool {
        streamActivities[topID] == .active || pipelines.values.contains { $0.parentStreamID == topID && streamActivities[$0.streamID] == .active }
    }

    private func notePointerInput(_ streamID: UInt32, position: NormalizedPoint) {
        guard let pipeline = pipelines[streamID], let top = pipelines[pipeline.parentStreamID ?? streamID] else { return }
        controls.notePointer(session: id)
        usedStreamID = top.streamID
        guard isControlsOnly else { return }
        lastOwnPointerInput = ProcessInfo.processInfo.systemUptime
        // A place in a dialog, in the window it belongs to: the client is told about that one only.
        let point = CoordinateMapper.globalPoint(position, in: pipeline.window.frame), frame = top.window.frame
        guard frame.width > 0, frame.height > 0 else { return }
        pointerReport.noteOwnMove(streamID: top.streamID, position: NormalizedPoint(
            x: (point.x - frame.minX) / frame.width, y: (point.y - frame.minY) / frame.height))
    }

    /// Everything this server does; file transfer only when it is turned on. Notifications are always listed: the
    /// setting is read when one is sent, so a client that asked while it was off gets them once it is turned on.
    /// No virtual game controller: CoreHID's `HIDVirtualDevice` needs an entitlement only a provisioning profile from
    /// Apple grants (spike S27, G-45), so clients keep sending pads as keys to this server.
    static func capabilities(for settings: ServerSettings.Snapshot) -> [ServerCapability] {
        // The rule shared with the Windows server (G-75 2-6): an explicit list, so a new case is never offered by default.
        ServerCapability.offered(by: .macOS, allowsFileTransfer: settings.allowsFileTransfer, hasVirtualGamepad: false)
    }

    // MARK: Window pictures

    /// Takes a lossless picture of the stream's window or display and sends it as a PNG (`FilePurpose.screenshot`).
    private func takeScreenshot(streamID: UInt32, requestID: UInt32) {
        guard !pendingScreenshots.contains(requestID) else { return }
        let queue = connection.queue
        @Sendable func fail(_ error: Error) {
            queue.async { [self] in
                pendingScreenshots.remove(requestID)
                send(.screenshotFailed(requestID: requestID, reason: error.clientDescription))
            }
        }
        guard let pipeline = pipelines[streamID], let endpoint = fileEndpointBox.value else {
            return fail(ScreenshotFile.Failure.notShared)
        }
        guard pendingScreenshots.insert(requestID).inserted else { return }
        pipeline.screenshot { result in
            switch result {
            case .failure(let error):
                fail(error)
            case .success(let image):
                DispatchQueue.global(qos: .userInitiated).async {
                    do {
                        let url = try ScreenshotFile.write(image, requestID: requestID)
                        queue.async { [self] in
                            guard pendingScreenshots.contains(requestID), fileEndpointBox.value === endpoint else {
                                ScreenshotFile.remove(url)
                                return
                            }
                            screenshotFiles[requestID] = url
                            endpoint.offer(urls: [url], purpose: .screenshot(requestID: requestID))
                        }
                    } catch {
                        fail(error)
                    }
                }
            }
        }
    }

    // MARK: Dragging files out of a window

    /// The client's pointer left a window during a forwarded drag: asks the drag what it carries.
    private func probeDragOut(streamID: UInt32, dragID: UInt32, position: NormalizedPoint) {
        let isAllowed = ServerSettings.current.withLock { $0.allowsFileTransfer }
        guard isAllowed, activeDragOut == nil, let target = inputTarget(streamID), let injector else {
            return send(.dragOutOffer(dragID: dragID, items: nil))
        }
        injector.probeDragOut(position: position, for: target) { [weak self, connection] urls in
            connection.queue.async {
                guard let self else { return }
                guard let urls, let items = try? FileManifest.build(urls: urls).items, !items.isEmpty else {
                    return self.send(.dragOutOffer(dragID: dragID, items: nil))
                }
                self.activeDragOut = dragID
                self.send(.dragOutOffer(dragID: dragID, items: items))
            }
        }
    }

    /// The client dropped the files locally: lets go of the remote drag over the catcher and sends what it took.
    private func requestDragOut(_ dragID: UInt32) {
        guard activeDragOut == dragID else { return }
        let endpoint = fileEndpointBox
        let connection = connection
        Task { @MainActor in
            DragCatcher.shared.drop { urls in
                connection.queue.async {
                    guard let urls else { return }
                    endpoint.value?.offer(urls: urls, purpose: .dragOut(dragID: dragID))
                }
            }
        }
        activeDragOut = nil
    }

    /// Files have arrived: drops them where the user dropped them, or, when no app takes them (or there is nowhere to
    /// drop: the window is gone, the screen is locked), keeps them in the save folder.
    private func deliver(_ offer: FileOffer, urls: [URL]) {
        let endpoint = fileEndpointBox
        @Sendable func save() {
            endpoint.value?.finishReceiving(transferID: offer.transferID, outcome: FileDelivery.save(urls))
        }
        guard case .drop(let streamID, let position) = offer.purpose, let target = inputTarget(streamID), let injector,
              !SessionMonitor.current(includesSystemDialog: false).isScreenLocked else { return save() }
        injector.drop(files: urls, at: position, for: target) { didDrop in
            if didDrop {
                // The app has the files where they are now (it may still be copying them): they stay in the staging folder.
                endpoint.value?.finishReceiving(transferID: offer.transferID, outcome: .dropped)
            } else {
                save()
            }
        }
    }

    private func makeFileEndpoint() -> FileTransferEndpoint {
        let root = FileDelivery.stagingRoot(for: config)
        DispatchQueue.global(qos: .utility).async { FileStaging.removeStale(in: root) }
        let connection = connection
        let endpoint = fileEndpointBox
        let made = FileTransferEndpoint(
            configuration: .init(ids: FileOffer.serverIDs, stagingRoot: root, quarantinesReceivedFiles: true, refusal: { offer in
                ServerSettings.current.withLock { $0.allowsFileTransfer }
                    ? nil : L10n.text("File transfer is turned off on this Mac.")
            }, maxOutgoingTransfers: .max), // the client cannot show a transfer queued here (and times out waiting for it)
            send: { connection.send(.control($0)) },
            sendPacket: { connection.send(.file($0)) },
            onUpdate: { [weak self] update in
                guard update.direction == .sending, case .screenshot(let requestID) = update.purpose, update.isFinal else { return }
                connection.queue.async { [weak self] in
                    guard let self else { return }
                    self.pendingScreenshots.remove(requestID)
                    if let url = self.screenshotFiles.removeValue(forKey: requestID) { ScreenshotFile.remove(url) }
                    switch update.phase {
                    case .failed(let reason), .finished(.failed(let reason)):
                        self.send(.screenshotFailed(requestID: requestID, reason: reason))
                    case .finished(.cancelled):
                        self.send(.screenshotFailed(requestID: requestID, reason: L10n.text("Cancelled")))
                    default: break
                    }
                }
            },
            onReceived: { [weak self] offer, urls in
                guard let self else { return }
                // The connection queue owns the streams and the injector.
                connection.queue.async { self.deliver(offer, urls: urls) }
            })
        return made
    }

    private static func mayMoveCaret(_ event: InputEvent) -> Bool {
        switch event {
        case .text, .key(_, true, _, _), .mouseUp: true
        default: false
        }
    }

    /// Reads where the caret is once the input sent so far has had a moment to take effect, and sends it if it moved.
    /// Checks of a stream do not pile up: input during one leads to one more afterwards.
    private func checkCaret(_ streamID: UInt32, after delay: TimeInterval) {
        guard pendingCaretChecks.insert(streamID).inserted else {
            caretRechecks.insert(streamID)
            return
        }
        connection.queue.asyncAfter(deadline: .now() + delay) { [self] in
            guard caretTrackedStreams.contains(streamID), let target = inputTarget(streamID), let injector else {
                pendingCaretChecks.remove(streamID)
                caretRechecks.remove(streamID)
                return
            }
            injector.run { [self] in
                let caret = CaretLocator.caret(windowID: target.windowID, processID: target.processID,
                                               frameHint: target.frameHint)
                    .map { CaretLocator.Caret(rect: $0.rect.integral, fontSize: $0.fontSize) }
                connection.queue.async { [self] in
                    pendingCaretChecks.remove(streamID)
                    if caretTrackedStreams.contains(streamID), sentCarets[streamID] != .some(caret) {
                        sentCarets[streamID] = .some(caret)
                        send(.textCaret(streamID: streamID, rect: caret?.rect, fontSize: caret?.fontSize))
                    }
                    if caretRechecks.remove(streamID) != nil { checkCaret(streamID, after: 0.1) }
                }
            }
        }
    }

    private func inputTarget(_ streamID: UInt32) -> InputInjector.Target? {
        guard let window = pipelines[streamID]?.window else { return nil }
        return InputInjector.Target(streamID: streamID, windowID: window.windowID, processID: window.processID, frameHint: window.frame,
                                    displayFrame: window.isDisplay ? window.frame : nil)
    }

    /// Sends an error and closes the connection once the error has been handed to the network.
    /// Tells the client why and ends the connection; nothing queued for it runs, and an authorization still running cannot
    /// let it in any more (review R5).
    private func reject(_ reason: String) {
        isFinished = true
        isAuthenticating = false
        queuedBeforeAuthentication.removeAll()
        connection.send(.control(.error(message: reason))) { [connection] _ in connection.cancel() }
    }

    /// Runs an async request and sends its reply, or an error message if it fails.
    private func perform(_ request: @escaping @Sendable () async throws -> ControlMessage) {
        Task { [connection] in
            do {
                connection.send(.control(try await request()))
            } catch {
                connection.send(.control(.error(message: error.clientDescription)))
            }
        }
    }

    private func openStream(_ request: OpenStream) {
        autoOpen.undecline(request.windowID)
        // The client chooses the profile, but never a frame rate above this server's setting (as on Windows).
        let encoding = EncodingPolicy.profile(requested: request.encoding, server: ServerSettings.current.withLock { $0.encoding })
        startStream(encoding: encoding, clientScale: request.clientScale,
                    priority: request.priority, parentStreamID: nil, requestedWindowID: request.windowID,
                    includesOwnApps: request.includesOwnApps ?? false) {
            try await WindowCatalog.openSource(request.windowID)
        }
    }

    /// A window of a streamed app was created or got the focus (G-99). It opens as a child stream when it is a dialog the
    /// window's picture cannot show (it reaches outside the window), and for this client when its own operation brought it
    /// up: a dialog or settings window as a child even inside the window, a document window as a window of its own.
    /// `UserOpenedWindowRule` decides.
    private func appWindowEvent(_ windowID: CGWindowID, trigger: UserOpenedWindowRule.Trigger, fromStreamID: UInt32) {
        // Measured from the notification, not from the end of the lookup below; the operation is the one made before it
        // (a key typed after the window came up does not take its place).
        let eventTime = ProcessInfo.processInfo.systemUptime
        connection.queue.asyncAfter(deadline: .now() + 0.15) { [self] in
            guard let from = pipelines[fromStreamID], !isStreamed(windowID) else { return }
            let processID = from.window.processID
            let operation = OperationLedger.shared.latest(processID: processID, atOrBefore: eventTime)
                .flatMap { $0.sessionID == id && pipelines[$0.topStreamID] != nil ? $0 : nil }
            // Every window event of the operation counts for the chain, in the order the events came (the lookups below
            // finish in any order), also one of a window that does not open: the first of two ⌘N windows loses the
            // focus to the second (A-64).
            let sincePreviousWindow = operation.flatMap {
                autoOpen.noteWindow(generation: $0.generation, sinceOperation: eventTime - $0.time)
            }
            guard autoOpen.reserve(windowID, trigger: trigger) else { return }
            let event = AppWindowEvent(windowID: windowID, processID: processID, trigger: trigger,
                                       fromTopStreamID: from.parentStreamID ?? fromStreamID, operation: operation,
                                       sinceOperation: operation.map { eventTime - $0.time },
                                       sincePreviousWindow: sincePreviousWindow, noticedAt: eventTime)
            lookUpAppWindow(event, attempt: 0)
        }
    }

    private struct AppWindowEvent {
        let windowID: CGWindowID
        let processID: pid_t
        let trigger: UserOpenedWindowRule.Trigger
        /// The top-level stream of the window whose tracker saw the notification (every window of the app sees it).
        let fromTopStreamID: UInt32
        let operation: OperationLedger.Operation?
        let sinceOperation: TimeInterval?
        /// From the operation's latest earlier window event that came in time (`AutoOpenBook.noteWindow`).
        let sincePreviousWindow: TimeInterval?
        /// When the notification came (`systemUptime`).
        let noticedAt: TimeInterval
    }

    /// Further lookups of a window an operation may have brought up while it is not on screen or not among the app's
    /// windows in Accessibility yet: Finder's ⌘N window gets there about 0.4 s after its focus notification, which is the
    /// only one it sends (G-99).
    private static let appWindowRetryDelays: [TimeInterval] = [0.15, 0.3, 0.45]

    /// How long after its notification a window at the place of a streamed window still on screen may yet turn out to be
    /// a new tab: the old tab leaves the screen around the focus change (Finder's ⌘T, 2026-12-17: before it), and
    /// `WindowTracker` gives a tab switch 250 ms. Past this the window is one the app put over the other (Finder's ⌘N
    /// cascade coming round). Looked up again every `tabSettleStep` until then.
    private static let tabSettleTime: TimeInterval = 0.5
    private static let tabSettleStep: TimeInterval = 0.15

    /// The event's operation, while it may still have brought the window up (`AutoOpenBook.usableOperation`). Not when
    /// the window it went to is being closed or is minimized: the app's next window comes to the front because of that
    /// (⌘W, ⌘M; G-109), as on the Windows server, whose stream has ended by then.
    private func usableOperation(of event: AppWindowEvent) -> OperationLedger.Operation? {
        AutoOpenBook.usableOperation(
            event.operation, sinceOperation: event.sinceOperation, sincePreviousWindow: event.sincePreviousWindow,
            isWithdrawn: event.operation.map { OperationLedger.shared.isWithdrawn(generation: $0.generation) } ?? false,
            hasStream: event.operation.map { pipelines[$0.topStreamID].map { !$0.hasLeftTheScreen } ?? false } ?? false)
    }

    private func lookUpAppWindow(_ event: AppWindowEvent, attempt: Int) {
        // The operation has not told yet whether it worked: the window waits for it, keeping the reservation (Codex R11).
        if let operation = event.operation,
           AutoOpenBook.waitsForOutcome(isUnsettled: OperationLedger.shared.isUnsettled(generation: operation.generation),
                                        sinceNotice: ProcessInfo.processInfo.systemUptime - event.noticedAt) {
            connection.queue.asyncAfter(deadline: .now() + 0.05) { [self] in
                lookUpAppWindow(event, attempt: attempt)
            }
            return
        }
        Task { [self] in
            let found = try? await WindowCatalog.appWindowCandidate(event.windowID, processID: event.processID)
            connection.queue.async { [self] in
                // Not on screen yet, or a focused window not yet among the app's windows in Accessibility (Finder's ⌘N
                // window sends only its focus, G-99; `AutoOpenBook.isNotReady`).
                let isNotReady = AutoOpenBook.isNotReady(
                    isFound: found != nil, isTopLevel: found?.isTopLevel ?? false, trigger: event.trigger,
                    tookFocusWhileLookedUp: autoOpen.tookFocusWhileLookedUp(event.windowID))
                let operation = usableOperation(of: event)
                if isNotReady, operation != nil, attempt < Self.appWindowRetryDelays.count,
                   pipelines[event.fromTopStreamID] != nil, !isStreamed(event.windowID) {
                    // Keeps the reservation meanwhile.
                    connection.queue.asyncAfter(deadline: .now() + Self.appWindowRetryDelays[attempt]) { [self] in
                        lookUpAppWindow(event, attempt: attempt + 1)
                    }
                    return
                }
                if let found, operation != nil, samePlace(of: found, event: event) == .shownWindow,
                   ProcessInfo.processInfo.systemUptime - event.noticedAt < Self.tabSettleTime,
                   pipelines[event.fromTopStreamID] != nil, !isStreamed(event.windowID) {
                    // A new tab or a window put over another one: waits for the old tab to leave the screen (or the
                    // stream to follow it, which makes this window streamed), keeping the reservation.
                    connection.queue.asyncAfter(deadline: .now() + Self.tabSettleStep) { [self] in
                        lookUpAppWindow(event, attempt: attempt)
                    }
                    return
                }
                defer { autoOpen.release(event.windowID) }
                guard let found, !isStreamed(event.windowID) else { return }
                decideAppWindow(found, event: event)
            }
        }
    }

    /// The app's other top-level windows this session streams.
    private func streamedWindows(of event: AppWindowEvent) -> [UInt32: StreamPipeline] {
        pipelines.filter { _, pipeline in
            pipeline.parentStreamID == nil && pipeline.window.processID == event.processID
                && pipeline.window.windowID != event.windowID
        }
    }

    /// Whether a streamed window of the app is at the window's place, and still on screen (`found.content` lists only the
    /// windows on screen).
    private func samePlace(of found: WindowCatalog.AppWindowCandidate, event: AppWindowEvent) -> AutoOpenBook.SamePlace {
        let onScreen = Set(found.content.windows.map(\.windowID))
        let places = streamedWindows(of: event).values.map { pipeline in
            let window = pipeline.window
            return AutoOpenBook.StreamedPlace(frame: window.frame, isOnScreen: onScreen.contains(window.windowID))
        }
        return AutoOpenBook.samePlace(found.window.frame, streamed: places)
    }

    private func decideAppWindow(_ found: WindowCatalog.AppWindowCandidate, event: AppWindowEvent) {
        let windowID = event.windowID, frame = found.window.frame
        let streamedWindows = streamedWindows(of: event)
        // The window the new one belongs to: the one the client's operation went to, or else the streamed window of the
        // app it overlaps most. The window whose tracker happened to see the notification first is not necessarily it (a
        // dialog inside window A reaches outside window B), nor is a child stream (no stream has a grandchild).
        let operation = usableOperation(of: event)
        let ownerID: UInt32
        if let operation {
            ownerID = operation.topStreamID
        } else {
            let overlap = { (rect: CGRect) -> CGFloat in
                let shared = rect.intersection(frame)
                return shared.isNull ? 0 : shared.width * shared.height
            }
            let best = streamedWindows.max { overlap($0.value.window.frame) < overlap($1.value.window.frame) }
            ownerID = best.flatMap { overlap($0.value.window.frame) > 0 ? $0.key : nil } ?? event.fromTopStreamID
        }
        guard let owner = pipelines[ownerID] else { return }
        let candidate = UserOpenedWindowRule.Candidate(
            trigger: event.trigger, isWindowRole: found.isTopLevel, isChildKind: found.isChild,
            reachesOutside: ChildDialogRule.reachesOutside(frame, owner: owner.window.frame),
            isTab: samePlace(of: found, event: event) == .hiddenWindow,
            isFocused: found.isFocused || autoOpen.tookFocusWhileLookedUp(windowID),
            sinceOperation: operation == nil ? nil : event.sinceOperation,
            operationKind: operation?.kind, isDeclined: autoOpen.isDeclined(windowID),
            sincePreviousWindow: operation == nil ? nil : event.sincePreviousWindow)
        let decision = UserOpenedWindowRule.decide(candidate)
        logAppWindow(found, candidate: candidate, decision: decision, ownerStreamID: ownerID)
        switch decision {
        case .none:
            return
        case .child:
            autoOpen.undecline(windowID)
            let window = found.window, content = found.content
            startStream(encoding: owner.requestedEncoding, clientScale: owner.clientScale, priority: owner.priority,
                        parentStreamID: ownerID) { (.window(window), content) }
        case .independent:
            guard let operation, found.isShareable,
                  autoOpen.shouldAnnounce(windowID, generation: operation.generation) else { return }
            autoOpen.undecline(windowID)
            announceOpenedWindow(WindowCatalog.info(found.window))
        }
    }

    /// Whether a stream of this session shows the window already.
    private func isStreamed(_ windowID: CGWindowID) -> Bool {
        pipelines.values.contains { $0.window.windowID == windowID }
    }

    /// A window of its own the client's operation brought up (protocol 28, G-100): the client opens it.
    private func announceOpenedWindow(_ window: WindowInfo) {
        Self.logger.notice("window \(window.windowID, privacy: .public) of \(window.appName, privacy: .public) came up by the client's operation: told the client to open it")
        send(.windowOpenedByInput(window: window))
    }

    private func logAppWindow(_ found: WindowCatalog.AppWindowCandidate, candidate: UserOpenedWindowRule.Candidate,
                              decision: UserOpenedWindowRule.Decision, ownerStreamID: UInt32) {
        let kind = found.kind
        Self.logger.notice("""
            app window \(found.window.windowID, privacy: .public) of \(found.window.owningApplication?.applicationName ?? "?", privacy: .public) \
            \(candidate.trigger.rawValue, privacy: .public): subrole \(kind?.subrole ?? "unknown", privacy: .public), \
            minimize button \(kind?.minimizeButton.rawValue ?? "unknown", privacy: .public), top level \(candidate.isWindowRole, privacy: .public), \
            focused \(candidate.isFocused, privacy: .public), outside \(candidate.reachesOutside, privacy: .public), \
            owner stream \(ownerStreamID, privacy: .public), tab \(candidate.isTab, privacy: .public), \
            operation \(candidate.sinceOperation.map { String(format: "%.2f s %@", $0, candidate.operationKind?.rawValue ?? "") } ?? "none", privacy: .public)\
            \(candidate.sincePreviousWindow.map { String(format: " after a window %.2f s", $0) } ?? "", privacy: .public) \
            declined \(candidate.isDeclined, privacy: .public) -> \(decision.rawValue, privacy: .public)
            """)
    }

    /// Records an operation of this client on a window (not on an entire screen): what the app brings up next opens here.
    /// The input queue runs it once the window is in front, just before the operation is posted: activating the app can
    /// take a second or two after the work queued before it, and the window comes up only after that (two keys sent
    /// together on an Intel Mac: 2.6 s, G-99), while a record made after a menu item's press could come later than the
    /// window it opened. Returns the generation, which `OperationLedger.withdraw` takes if the operation fails, or, with
    /// `isUnsettled`, `OperationLedger.settle` once it ran. Nil for an entire screen or a stream that is gone.
    private func operationRecorder(_ kind: UserOpenedWindowRule.OperationKind, streamID: UInt32,
                                   target: InputInjector.Target, isUnsettled: Bool = false) -> (@Sendable () -> UInt64)? {
        guard target.displayFrame == nil, let pipeline = pipelines[streamID] else { return nil }
        let sessionID = id, processID = target.processID, topStreamID = pipeline.parentStreamID ?? streamID
        let windowID = pipelines[topStreamID]?.window.windowID ?? target.windowID
        return { [controls] in
            // An operation of a client without a picture is one of the client that shows the window: what it brings up opens
            // there (G-118).
            if let shown = controls.operatedView(session: sessionID, windowID: windowID) {
                return OperationLedger.shared.record(processID: processID, sessionID: shown.session, streamID: shown.streamID,
                                                     topStreamID: shown.streamID, kind: kind, isUnsettled: isUnsettled)
            }
            return OperationLedger.shared.record(processID: processID, sessionID: sessionID, streamID: streamID,
                                          topStreamID: topStreamID, kind: kind, isUnsettled: isUnsettled)
        }
    }

    /// Stops and forgets a stream. A dialog's window is drawn in its window's picture again (it was left out while it had a
    /// stream of its own).
    @discardableResult
    private func removePipeline(_ streamID: UInt32) -> StreamPipeline? {
        dispatchPrecondition(condition: .onQueue(connection.queue))
        guard let pipeline = pipelines.removeValue(forKey: streamID) else { return nil }
        pipeline.stop()
        streamActivities.removeValue(forKey: streamID)
        OperationLedger.shared.forget(sessionID: id, streamID: streamID)
        controls.endStream(session: id, streamID: streamID)
        pointerReport.endStream(streamID)
        if usedStreamID == streamID { usedStreamID = nil }
        let windowID = pipeline.window.windowID
        if let parentID = pipeline.parentStreamID, let parent = pipelines[parentID] {
            controls.setActive(session: id, streamID: parentID, isActive: isWatched(parentID))
            if !isStreamed(windowID) { parent.includeWindow(windowID) }
        }
        return pipeline
    }

    /// `requestedWindowID` is the window the client asked for; nil for a stream the server opens by itself.
    private func startStream(encoding: EncodingProfile, clientScale: Double, priority: StreamPriority, parentStreamID: UInt32?,
                             requestedWindowID: UInt32? = nil, includesOwnApps: Bool = false,
                             lookup: @escaping @Sendable () async throws -> (StreamSource, SCShareableContent)) {
        dispatchPrecondition(condition: .onQueue(connection.queue))
        let streamID = nextStreamID
        nextStreamID += 1
        let connection = connection
        Task { [self] in
            do {
                let (source, content) = try await lookup()
                let pipeline = try StreamPipeline(
                    streamID: streamID, parentStreamID: parentStreamID, source: source, content: content, encoding: encoding,
                    clientScale: clientScale, priority: priority, videoLimit: videoLimit, includesOwnApps: includesOwnApps,
                    send: { message, completion in connection.send(message, completion: completion) },
                    onChildWindow: { [weak self] windowID, trigger in self?.appWindowEvent(windowID, trigger: trigger, fromStreamID: streamID) },
                    onWindowSwitch: { [weak self] window in
                        guard let self else { return }
                        controls.follow(session: id, streamID: streamID, window: window)
                    },
                    onEnded: { [weak self] reason in self?.streamEnded(streamID, reason: reason) })
                // Register and inherit the latest parent state before capture starts. A concurrent activity message
                // either precedes this registration or finds the child already registered.
                guard connection.queue.sync(execute: { self.registerPipeline(pipeline) }) else {
                    pipeline.stop()
                    throw WindowCatalogError.windowNotFound(source.info.windowID)
                }
                let started = try await pipeline.start()
                Self.logger.info("stream \(streamID) started: \(started.window.appName, privacy: .public) \(String(describing: started.encoding), privacy: .public)")
                connection.send(.control(.streamStarted(started)))
                // The sound follows only once the picture runs: its shareable-content lookup and its own SCStream would
                // otherwise queue in replayd ahead of the window's capture (G-79). The Windows server does the same.
                connection.queue.async {
                    self.startedStreamIDs.insert(streamID)
                    self.updateAudioTarget()
                }
            } catch {
                Self.logger.error("stream \(streamID) failed: \(error.localizedDescription, privacy: .public)")
                connection.queue.async {
                    self.removePipeline(streamID)
                    self.updateAudioTarget()
                }
                // The client never heard of this stream: a window it asked for gets an error (which also ends its wait for
                // the window, as the Windows server answers), a dialog the server opened by itself gets nothing (G-75 L3).
                if parentStreamID == nil {
                    connection.send(.control(.error(message: error.clientDescription, windowID: requestedWindowID)))
                }
            }
        }
    }

    private func registerPipeline(_ pipeline: StreamPipeline) -> Bool {
        dispatchPrecondition(condition: .onQueue(connection.queue))
        guard isAuthenticated else { return false }
        let activity: StreamActivity
        if let parentID = pipeline.parentStreamID {
            // Two lookups of one dialog may both get here (G-99): the second one is not a second window.
            guard let inherited = streamActivities[parentID], let parent = pipelines[parentID],
                  !isStreamed(pipeline.window.windowID) else { return false }
            activity = inherited
            parent.excludeWindow(pipeline.window.windowID)
        } else {
            activity = .active
        }
        pipelines[pipeline.streamID] = pipeline
        streamActivities[pipeline.streamID] = activity
        pipeline.setActivity(activity)
        return true
    }

    private func setStreamActivity(_ streamID: UInt32, activity: StreamActivity) {
        dispatchPrecondition(condition: .onQueue(connection.queue))
        guard let pipeline = pipelines[streamID] else { return }
        streamActivities[streamID] = activity
        pipeline.setActivity(activity)
        for child in pipelines.values where child.parentStreamID == streamID {
            streamActivities[child.streamID] = activity
            child.setActivity(activity)
        }
        let topID = pipeline.parentStreamID ?? streamID
        controls.setActive(session: id, streamID: topID, isActive: isWatched(topID))
    }

    private func streamEnded(_ streamID: UInt32, reason: String) {
        connection.queue.async { [self] in
            guard removePipeline(streamID) != nil else { return }
            elementStore.invalidate(streamID: streamID)
            injector?.streamEnded(streamID)
            send(.streamEnded(streamID: streamID, reason: reason))
            updateAudioTarget()
        }
    }

    private func requestElements(streamID: UInt32, requestID: UInt32, query: ElementQuery) {
        guard let target = inputTarget(streamID) else {
            send(.elementsFailed(requestID: requestID, reason: "Stream is not open"))
            return
        }
        let store = elementStore
        let connection = connection
        elementQueue.async {
            switch ElementTreeReader.read(target: target, query: query, cache: store) {
            case .success(let snapshot):
                connection.send(.control(.elementTree(requestID: requestID, snapshot: snapshot)))
            case .failure(let failure):
                connection.send(.control(.elementsFailed(requestID: requestID, reason: failure.message)))
            }
        }
    }

    /// Reads the log off the connection queue (the log store can take a moment) and answers on the connection.
    private func requestLogs(requestID: UInt32, query: LogQuery) {
        let connection = connection
        DispatchQueue.global(qos: .utility).async {
            do {
                let selection = try ServerLogReader.read(query: query)
                connection.send(.control(.logs(requestID: requestID, lines: selection.lines, truncated: selection.truncated)))
            } catch {
                connection.send(.control(.logsFailed(requestID: requestID, reason: "The server log could not be read: \(error.localizedDescription)")))
            }
        }
    }

    private func performElementAction(streamID: UInt32, requestID: UInt32, generation: UInt64,
                                      elementID: UInt32, action: ElementAction) {
        guard SessionMonitor.current(includesSystemDialog: false).acceptsInput else {
            send(.elementActionResult(requestID: requestID, error: "The remote screen is locked or inactive"))
            return
        }
        guard let target = inputTarget(streamID), let injector else {
            send(.elementActionResult(requestID: requestID, error: "Stream is not open"))
            return
        }
        let lookup = elementStore.lookup(
            streamID: streamID, generation: generation, elementID: elementID,
            windowID: target.windowID, isDisplay: target.displayFrame != nil, windowFrame: target.frameHint)
        guard case .success(let axElement) = lookup else {
            if case .failure(let failure) = lookup {
                send(.elementActionResult(requestID: requestID, error: failure.message))
            }
            return
        }
        let connection = connection
        let recorder = operationRecorder(.key, streamID: streamID, target: target, isUnsettled: true)
        injector.activateAndRun(for: target) {
            let generation = recorder?()
            let error = ElementTreeReader.perform(action, on: axElement)
            // A failed action did nothing: it brings no window up (G-99).
            if let generation { OperationLedger.shared.settle(processID: target.processID, generation: generation, didWork: error == nil) }
            connection.send(.control(.elementActionResult(requestID: requestID, error: error)))
        }
    }

    /// Types the password into the lock screen. Only while the screen is locked, at most every few seconds;
    /// the password is neither logged nor kept.
    private func unlockScreen(password: String) {
        guard SessionMonitor.current(includesSystemDialog: false).isScreenLocked, let injector else { return }
        guard Date().timeIntervalSince(lastUnlockAttempt) >= Self.unlockAttemptInterval else {
            send(.error(message: L10n.text("Wait a few seconds before trying to unlock again.")))
            return
        }
        lastUnlockAttempt = Date()
        Self.logger.notice("unlocking the screen for a client")
        injector.unlock(password: password)
        injector.run { [connection] in
            // The lock screen needs a moment to check the password.
            Thread.sleep(forTimeInterval: Self.unlockCheckDelay)
            if SessionMonitor.current(includesSystemDialog: false).isScreenLocked {
                connection.send(.control(.error(message: L10n.text("Could not unlock the remote machine. Check the password."))))
            }
        }
    }

    private static let unlockAttemptInterval: TimeInterval = 5
    private static let unlockCheckDelay: TimeInterval = 3

    private func setAudioMode(_ mode: AudioMode) {
        audioMode = mode
        guard mode != .off else {
            audio?.stop()
            audio = nil
            return
        }
        if audio == nil {
            do {
                audio = try AudioPipeline { [connection] message in connection.send(message) }
            } catch {
                Self.logger.error("audio unavailable: \(error.localizedDescription, privacy: .public)")
                send(.audioEnded(reason: L10n.text("Remote sound is not available: \(error.clientDescription)")))
                return
            }
        }
        updateAudioTarget()
    }

    /// In `viewedApps` mode the sound follows the apps of the open windows (dialogs belong to the same apps); a
    /// display shows every app, so it brings the whole Mac's sound. Without open windows there is nothing to hear, in
    /// `entireMac` mode too.
    /// Only streams whose capture has started count: another window being opened at the same time is left out until its
    /// own picture runs, also when this runs for a stream that started, ended or for a change of the audio mode (review
    /// of f1bbcef..f1c51b2, 2026-12-04).
    private func updateAudioTarget() {
        startedStreamIDs.formIntersection(pipelines.keys)
        guard let audio else { return }
        let started = pipelines.filter { startedStreamIDs.contains($0.key) }.values
        guard !started.isEmpty else { return audio.setTarget(nil) }
        let isEntireMac = audioMode == .entireMac || started.contains { $0.window.isDisplay }
        audio.setTarget(isEntireMac ? .entireMac : .apps(Set(started.map { $0.window.processID })))
    }
}
