import DMClient
import DMLocalization
import DMProtocol
import DMTheme
import SwiftUI

/// One server: a header with its state and actions, a banner while its screen is locked, and its windows as cards.
struct ServerDetailView: View {
    let manager: ConnectionManager
    let entry: ServerEntry
    @Binding var searchText: String
    @State private var isUnlocking = false
    @State private var isChoosingWidgets = false
    @State private var hint: OnboardingHint?
    @Environment(\.allowsMainScreenHints) private var allowsHints
    @Environment(\.startControlsOnly) private var startControlsOnly
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif

    var body: some View {
        GeometryReader { geometry in
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    header
                    if let startControlsOnly, let connection = entry.connection, connection.state == .connected {
                        Button { startControlsOnly(connection) } label: { Label(L10n.text("Headless Mode"), systemImage: "av.remote") }
                            .buttonStyle(.bordered)
                            .controlSize(.large)
                            .accessibilityIdentifier("ControlsOnlyButton")
                    }
                    if let connection = entry.connection, connection.state == .connected,
                       let session = connection.sessionState, !session.acceptsInput {
                        LockBanner(state: session, remoteName: connection.serverPlatform.displayName,
                                   unlock: connection.supports(.screenUnlock) ? { isUnlocking = true } : nil)
                    }
                    if let connection = entry.connection, let error = connection.lastError {
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            Label(error, systemImage: "exclamationmark.triangle.fill")
                                .font(.callout)
                                .foregroundStyle(DeskMeltTheme.danger)
                            Button(action: connection.clearError) {
                                Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                            }
                            .buttonStyle(.plain)
                            .help(L10n.text("Dismiss"))
                            .accessibilityLabel(L10n.text("Dismiss"))
                        }
                    }
                    apps
                    widgets
                    windows(availableWidth: max(1, geometry.size.width - 48))
                }
                .padding(24)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .overlay(alignment: .top) {
            if let hint {
                HintCallout(hint: hint, onShowShortcuts: nil) { self.hint = nil }
                    .padding(.top, 12)
                    .padding(.horizontal, 16)
                    .transition(.opacity)
            }
        }
        .animation(DeskMeltTheme.animation, value: hint)
        .onChange(of: allowsHints && listsSomething, initial: true) { _, isReady in
            if isReady { offerHint() }
        }
        // "Show Hints Again" in another window (the Mac's settings) clears the list while this screen is up.
        .onChange(of: manager.settings.seenHints) { _, seen in
            if seen.isEmpty, allowsHints, listsSomething { offerHint() }
        }
        .navigationTitle(entry.name)
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .sheet(isPresented: $isChoosingWidgets) {
            if let connection = entry.connection {
                WidgetPickerView(connection: connection) { isChoosingWidgets = false }
            }
        }
        .sheet(isPresented: $isUnlocking) {
            if let connection = entry.connection {
                UnlockView(serverName: entry.name) { connection.unlock(password: $0) }
            }
        }
    }

    /// The server screen's one-time hint, unless one is up or it was seen.
    private func offerHint() {
        guard hint == nil, let next = OnboardingRule.hint(for: .serverShown, seenHints: manager.settings.seenHints) else { return }
        manager.settings.seenHints = OnboardingRule.marking(next, seen: manager.settings.seenHints)
        hint = next
    }

    /// The server is connected and lists windows or apps: what its hint explains is on the screen (G-80).
    private var listsSomething: Bool {
        guard let connection = entry.connection, connection.state == .connected else { return false }
        return !connection.windows.isEmpty || !connection.apps.isEmpty
    }

    // MARK: Header

    private var header: some View {
        HStack(alignment: .center, spacing: 16) {
            ServerIcon(size: 56, platform: entry.platform)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    if manager.settings.windowBorder == .server {
                        StatusDot(DeskMeltTheme.serverColors[ServerColor.index(for: "\(entry.host):\(entry.port)")])
                    }
                    Text(entry.name).font(.title2.weight(.semibold)).lineLimit(1)
                    StatePill(connection: entry.connection).fixedSize()
                }
                Text(verbatim: "\(entry.host):\(entry.port)")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if let detail = encodingDescription {
                    Text(detail)
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            Spacer()
            actions
        }
        .cardStyle(padding: 20)
    }

    @ViewBuilder
    private var actions: some View {
        if let connection = entry.connection, connection.state != .closed, !isFailed(connection) {
            actionButtons(for: connection)
                .controlSize(.large)
        } else {
            Button(L10n.text("Connect")) { manager.connect(host: entry.host, port: entry.port) }
                .buttonStyle(.brand)
                .controlSize(.large)
                .disabled(!manager.servers.hasPairingCode(host: entry.host, port: entry.port))
                .help(L10n.text("Connects with the saved pairing code"))
        }
    }

    /// Refresh and Disconnect: with labels side by side, or, where the card has no room for them (an iPhone), as two
    /// icons one above the other so that the server's name and address keep the width.
    @ViewBuilder
    private func actionButtons(for connection: HostConnection) -> some View {
        let refresh = Button {
            connection.refreshWindows()
        } label: {
            Label(L10n.text("Refresh"), systemImage: "arrow.clockwise")
        }
        .disabled(connection.state != .connected)
        let disconnect = Button { manager.remove(connection) } label: {
            Label(L10n.text("Disconnect"), systemImage: "xmark")
        }
        if usesIconActions {
            VStack(spacing: 8) {
                refresh
                disconnect
            }
            .labelStyle(.iconOnly)
        } else {
            HStack(spacing: 8) {
                refresh.labelStyle(.titleAndIcon)
                disconnect.labelStyle(.titleOnly)
            }
        }
    }

    private var usesIconActions: Bool {
        #if os(iOS)
        sizeClass == .compact
        #else
        false
        #endif
    }

    private func isFailed(_ connection: HostConnection) -> Bool {
        if case .failed = connection.state { true } else { false }
    }

    private var encodingDescription: String? {
        guard let encoding = entry.connection?.defaultEncoding, entry.connection?.state == .connected else { return nil }
        let codec = encoding.codec == .hevc ? "HEVC" : "H.264"
        return [codec, encoding.lowLatency ? L10n.text("Low latency") : nil, encoding.scale == .native ? "Retina" : "1x"]
            .compactMap { $0 }.joined(separator: " · ")
    }

    // MARK: Apps

    @ViewBuilder
    private var apps: some View {
        if let connection = entry.connection, connection.state == .connected, !connection.apps.isEmpty {
            let sorted = connection.sortedApps(connection.apps)
            let query = searchText.trimmingCharacters(in: .whitespaces)
            let shown = sorted.filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }
            if !shown.isEmpty {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 12) {
                        Text(L10n.text("Apps")).font(.headline)
                        Spacer(minLength: 0)
                        Menu {
                            ForEach(AppListSortOrder.allCases, id: \.self) { order in
                                Button {
                                    manager.settings.appListSortOrder = order
                                } label: {
                                    if manager.settings.appListSortOrder == order {
                                        Label(L10n.text(order.title), systemImage: "checkmark")
                                    } else {
                                        Text(L10n.text(order.title))
                                    }
                                }
                            }
                        } label: {
                            Label(L10n.text(manager.settings.appListSortOrder.title), systemImage: "arrow.up.arrow.down")
                                .frame(minHeight: 44)
                        }
                        .fixedSize(horizontal: true, vertical: false)
                        .accessibilityLabel(L10n.text("Sort Apps"))
                        .accessibilityValue(L10n.text(manager.settings.appListSortOrder.title))
                        .accessibilityIdentifier("appSortOrder")
                    }
                    ScrollView(.horizontal) {
                        HStack(alignment: .top, spacing: 12) {
                            ForEach(shown) { app in
                                AppTile(app: app, icon: connection.appIcons[app.bundleID],
                                        isLaunching: connection.launchingApps.contains(app.bundleID),
                                        launch: { connection.launch(app) }, quit: { connection.quit(bundleID: app.bundleID) })
                            }
                        }
                        .padding(.vertical, 6)
                    }
                    .scrollIndicators(.hidden)
                }
            }
        }
    }

    /// The server's desktop widgets (G-102): which of them the stage or the panel shows, and the way to choose them.
    @ViewBuilder
    private var widgets: some View {
        if let connection = entry.connection, connection.supportsWidgets {
            let keys = connection.chosenWidgetKeys
            let chosen = connection.chosenWidgets
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(L10n.text("Widgets")).font(.headline)
                // A list without any of the chosen widgets is not "not listed" (agy R24).
                Text(keys.isEmpty ? L10n.text("None chosen")
                     : chosen.isEmpty && connection.widgetList != nil ? L10n.text("Not on the server now")
                     : chosen.isEmpty ? L10n.text("Not listed yet")
                     : chosen.map(\.title).formatted(.list(type: .and, width: .narrow)))
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                Spacer(minLength: 0)
                Button(L10n.text("Choose…")) { isChoosingWidgets = true }
                    .frame(minHeight: 44)
                    .accessibilityIdentifier("chooseWidgets")
            }
        }
    }

    // MARK: Windows

    @ViewBuilder
    private func windows(availableWidth: CGFloat) -> some View {
        if let connection = entry.connection, connection.state == .connected {
            let shown = connection.sortedWindows(filtered(connection.windows))
            HStack(spacing: 12) {
                Spacer(minLength: 0)
                // No `step:`: macOS draws a tick for every step. The binding snaps to 5% itself.
                Slider(value: Binding(get: { manager.settings.windowCardScale },
                                      set: { manager.settings.windowCardScale = ($0 * 20).rounded() / 20 }),
                       in: ClientSettings.windowCardScaleRange)
                    .frame(minWidth: 60, maxWidth: 160, minHeight: 44)
                    .accessibilityLabel(L10n.text("Card Size"))
                    .accessibilityValue(Text(manager.settings.windowCardScale, format: .percent.precision(.fractionLength(0))))
                    .accessibilityIdentifier("windowCardSize")
                    .help(L10n.text("Card Size"))
                Menu {
                    ForEach(WindowListSortOrder.allCases, id: \.self) { order in
                        Button {
                            manager.settings.windowListSortOrder = order
                        } label: {
                            if manager.settings.windowListSortOrder == order {
                                Label(L10n.text(order.title), systemImage: "checkmark")
                            } else {
                                Text(L10n.text(order.title))
                            }
                        }
                    }
                } label: {
                    Label(L10n.text(manager.settings.windowListSortOrder.title), systemImage: "arrow.up.arrow.down")
                        .frame(minHeight: 44)
                }
                .fixedSize(horizontal: true, vertical: false)
                .accessibilityLabel(L10n.text("Sort Windows"))
                .accessibilityValue(L10n.text(manager.settings.windowListSortOrder.title))
                .accessibilityIdentifier("windowSortOrder")
            }
            if connection.windows.isEmpty, connection.isLoadingWindows {
                // The list has not come yet: an empty one would look like "no windows".
                HStack {
                    ProgressView().controlSize(.small)
                    Text(L10n.text("Loading Windows…")).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, minHeight: 120)
                .accessibilityIdentifier("windowListLoading")
            } else if connection.windows.isEmpty {
                ContentUnavailableView(L10n.text("No Windows"), systemImage: "macwindow",
                                       description: Text(L10n.text("Launch an app above or on the remote machine, then refresh.")))
            } else if shown.isEmpty {
                ContentUnavailableView.search(text: searchText)
            } else {
                let scale = manager.settings.windowCardScale
                let columns = [GridItem(.adaptive(minimum: min(200 * scale, availableWidth), maximum: 280 * scale), spacing: 20)]
                LazyVGrid(columns: columns, alignment: .leading, spacing: 20) {
                    ForEach(shown) { window in
                        WindowCard(window: window, thumbnail: connection.thumbnails[window.windowID],
                                   isOpen: connection.openWindowIDs.contains(window.windowID),
                                   open: { connection.open(window) },
                                   onCloseRemote: { connection.closeRemote(window) },
                                   onStopViewing: { connection.stopViewing(windowID: window.windowID) },
                                   onQuit: { if let bundleID = window.bundleID { connection.quit(bundleID: bundleID) } })
                    }
                }
            }
        } else if entry.connection.map(isConnecting) == true {
            HStack {
                ProgressView().controlSize(.small)
                Text(connectingText).foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity)
            .padding(.top, 40)
        }
    }

    private func isConnecting(_ connection: HostConnection) -> Bool {
        switch connection.state {
        case .connecting, .reconnecting: true
        default: false
        }
    }

    private var connectingText: String {
        if case .reconnecting(let attempt) = entry.connection?.state { return L10n.text("Reconnecting (attempt \(attempt))…") }
        return L10n.text("Connecting…")
    }

    private func filtered(_ windows: [WindowInfo]) -> [WindowInfo] {
        let query = searchText.trimmingCharacters(in: .whitespaces)
        guard !query.isEmpty else { return windows }
        return windows.filter { $0.appName.localizedCaseInsensitiveContains(query) || $0.title.localizedCaseInsensitiveContains(query) }
    }
}

/// Connection state as a small colored capsule.
private struct StatePill: View {
    let connection: HostConnection?

    var body: some View {
        HStack(spacing: 5) {
            ConnectionIndicator(connection: connection)
            Text(text)
        }
        .font(.caption.weight(.medium))
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(DeskMeltTheme.brandLight, in: Capsule())
    }

    private var text: String {
        switch connection?.state {
        case .connected: connection?.sessionState?.isScreenLocked == true ? L10n.text("Locked") : L10n.text("Connected")
        case .connecting: L10n.text("Connecting")
        case .reconnecting: L10n.text("Reconnecting")
        case .failed: L10n.text("Failed")
        case .closed, nil: L10n.text("Not Connected")
        }
    }
}

private struct LockBanner: View {
    let state: RemoteSessionState
    let remoteName: String
    /// Nil when the server cannot type into its lock screen (Windows): it has to be unlocked at the computer.
    let unlock: (() -> Void)?

    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: state.isScreenLocked ? "lock.fill" : "person.2.fill")
                .font(.title2)
                .foregroundStyle(DeskMeltTheme.warning)
                .frame(width: 32)
            VStack(alignment: .leading, spacing: 2) {
                Text(state.isScreenLocked ? L10n.text("The remote \(remoteName) is locked") : L10n.text("The remote \(remoteName)'s session is not active"))
                    .font(.headline)
                Text(detail)
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            if state.isScreenLocked, let unlock {
                Button(L10n.text("Unlock…"), action: unlock)
                    .buttonStyle(.brand)
            }
        }
        .cardStyle(accent: DeskMeltTheme.warning)
    }

    private var detail: String {
        if !state.isScreenLocked { return L10n.text("Another user is on its display; input does not reach your apps.") }
        return unlock == nil ? L10n.text("Unlock it at the computer; its windows take no input meanwhile.")
            : L10n.text("You can see its windows, but keyboard and mouse reach the lock screen.")
    }
}

/// A launchable remote app, in the server's Dock order.
private struct AppTile: View {
    let app: LaunchableApp
    let icon: CGImage?
    let isLaunching: Bool
    let launch: () -> Void
    let quit: () -> Void
    @State private var isHovered = false

    var body: some View {
        Button(action: launch) {
            VStack(spacing: 5) {
                ZStack {
                    if let icon {
                        Image(decorative: icon, scale: 1).resizable().scaledToFit()
                    } else {
                        Image(systemName: "app.dashed").font(.system(size: 36)).foregroundStyle(.secondary)
                    }
                    if isLaunching { ProgressView().controlSize(.small) }
                }
                .frame(width: 48, height: 48)
                Text(app.name).font(.caption).lineLimit(1)
                Circle().fill(.secondary).frame(width: 4, height: 4).opacity(app.isRunning ? 1 : 0)
            }
            .frame(width: 80)
            .padding(.vertical, 4)
            .contentShape(Rectangle())
            .offset(y: isHovered ? -4 : 0)
        }
        .buttonStyle(.plain)
        .disabled(isLaunching)
        .onHover { hovering in
            withAnimation(DeskMeltTheme.animation) { isHovered = hovering }
        }
        .contextMenu {
            Button(L10n.text("Open"), action: launch)
            if app.isRunning { Button(L10n.text("Quit \(app.name)"), role: .destructive, action: quit) }
        }
        .help(L10n.text("Launch \(app.name) on the remote machine"))
    }
}

/// A remote window: its thumbnail, app and title. Lifts on hover; marked while it is open here.
private struct WindowCard: View {
    let window: WindowInfo
    let thumbnail: CGImage?
    let isOpen: Bool
    let open: () -> Void
    let onCloseRemote: () -> Void
    let onStopViewing: () -> Void
    let onQuit: () -> Void
    @State private var isHovered = false

    var body: some View {
        Button(action: open) {
            VStack(alignment: .leading, spacing: 10) {
                ZStack(alignment: .topTrailing) {
                    RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.large)
                        .fill(.quaternary.opacity(0.6))
                        .aspectRatio(16 / 10, contentMode: .fit)
                        .overlay {
                            if let thumbnail {
                                Image(decorative: thumbnail, scale: 1)
                                    .resizable()
                                    .scaledToFit()
                                    .padding(8)
                                    .shadow(color: .black.opacity(0.18), radius: 6, y: 2)
                            } else {
                                Image(systemName: window.isDisplay ? "display" : window.isMinimized == true ? "minus.rectangle" : "macwindow")
                                    .font(.largeTitle)
                                    .foregroundStyle(.tertiary)
                            }
                        }
                    HStack(spacing: 4) {
                        if window.isMinimized == true {
                            Text(L10n.text("Minimized"))
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 7)
                                .padding(.vertical, 2)
                                .background(.regularMaterial, in: Capsule())
                        }
                        if isOpen {
                            Text(L10n.text("Open"))
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(.white)
                                .padding(.horizontal, 7)
                                .padding(.vertical, 2)
                                .background(DeskMeltTheme.brandGradient, in: Capsule())
                        }
                    }
                    .lineLimit(1)
                    .padding(8)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(window.appName).font(.callout.weight(.semibold)).lineLimit(1)
                    Text(window.title.isEmpty ? " " : window.title)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                .padding(.horizontal, 4)
            }
            .padding(10)
            .background(.background, in: cardShape)
            .overlay(cardShape.strokeBorder(borderColor, lineWidth: borderWidth))
            .shadow(color: shadowColor, radius: shadowRadius, y: shadowOffset)
            .offset(y: liftOffset)
            .contentShape(cardShape)
        }
        .buttonStyle(.plain)
        .overlay(alignment: .topLeading) {
            if showsStopButton {
                Button(action: onStopViewing) {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 20))
                        .symbolRenderingMode(.palette)
                        .foregroundStyle(.white, Color.black.opacity(0.65))
                        .padding(Self.stopButtonMargin)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(18 - Self.stopButtonMargin)
                .offset(y: liftOffset)
                .help(L10n.text("Stop Viewing"))
                .accessibilityLabel(L10n.text("Stop Viewing"))
            }
        }
        .onHover { hovering in
            withAnimation(DeskMeltTheme.animation) { isHovered = hovering }
        }
        .help(window.title.isEmpty ? window.appName : "\(window.appName) — \(window.title)")
        .contextMenu {
            Button(window.isMinimized == true ? L10n.text("Restore and Open") : isOpen ? L10n.text("Show") : L10n.text("Open"), action: open)
            if isOpen { Button(L10n.text("Stop Viewing"), action: onStopViewing) }
            if !window.isDisplay {
                Divider()
                // Also for a window the server cannot send input to (W-45): the close it posts reaches an elevated window.
                Button(L10n.text("Close on Remote Machine"), role: .destructive, action: onCloseRemote)
                if window.bundleID != nil { Button(L10n.text("Quit \(window.appName)"), role: .destructive, action: onQuit) }
            }
        }
    }

    /// Around the circle, part of the button: fingers need more than a pointer.
    private static var stopButtonMargin: CGFloat {
        #if os(macOS)
        0
        #else
        12
        #endif
    }

    /// A Mac shows it under the pointer, a touch screen always.
    private var showsStopButton: Bool {
        #if os(macOS)
        isHovered && isOpen && !window.isDisplay
        #else
        isOpen
        #endif
    }

    private var cardShape: RoundedRectangle { RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.card) }
    private var borderColor: Color { isOpen ? DeskMeltTheme.brand.opacity(0.6) : DeskMeltTheme.cardBorder }
    private var borderWidth: CGFloat { isOpen ? 1.5 : 1 }
    private var shadowColor: Color { DeskMeltTheme.shadow.opacity(isHovered ? 0.16 : 0.08) }
    private var shadowRadius: CGFloat { isHovered ? 10 : 4 }
    private var shadowOffset: CGFloat { isHovered ? 6 : 2 }
    private var liftOffset: CGFloat { isHovered ? -4 : 0 }
}
