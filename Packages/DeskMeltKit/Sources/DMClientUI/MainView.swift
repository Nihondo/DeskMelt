import DMClient
import DMLocalization
import DMProtocol
import DMTheme
import DMTransport
import SwiftUI

extension EnvironmentValues {
    /// Opens the settings from the main screen's gear (iPad / iPhone: the settings sheet; the Mac has `SettingsLink`).
    @Entry public var openClientSettings: (() -> Void)?
    /// Turns this device into the server's keyboard, trackpad and game pad (G-118); nil where the app has none on its screen.
    @Entry public var startControlsOnly: ((HostConnection) -> Void)?
    /// Another button beside the gear (the iPad's "Windows (n)", the way back to the stage while windows are open).
    @Entry public var mainToolbarExtra: AnyView?
    /// Whether something covers the main screen (the iPad's stage). Its search field is then disabled: hidden under the stage it
    /// still took the focus from the stage's text field when the software keyboard's Tab key looked for the next field (I-20).
    @Entry public var isMainScreenCovered = false
}

/// The client's main window: servers in the sidebar (saved ones and computers on the tailnet), the selected server's
/// windows as cards. Shared by the Mac and (later) iPad apps; the platform adds its own banner through `accessory`.
public struct MainView<Accessory: View>: View {
    private let manager: ConnectionManager
    private let peerProvider: (any PeerProvider)?
    private let accessory: Accessory
    @State private var selection: SidebarItem?
    @State private var addServerRequest: AddServerRequest?
    @State private var searchText = ""
    @Environment(\.openClientSettings) private var openClientSettings
    @Environment(\.mainToolbarExtra) private var toolbarExtra
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif

    public init(manager: ConnectionManager, peerProvider: (any PeerProvider)?, @ViewBuilder accessory: () -> Accessory) {
        self.manager = manager
        self.peerProvider = peerProvider
        self.accessory = accessory()
    }

    public var body: some View {
        NavigationSplitView {
            ServerSidebar(manager: manager, peerProvider: peerProvider, selection: $selection,
                          addServer: { addServerRequest = AddServerRequest(host: "") })
                .navigationSplitViewColumnWidth(min: 200, ideal: 230, max: 320)
                #if os(iOS)
                // Where the list fills the screen (compact width) the detail is not on it: the gear is on the list's own bar.
                .toolbar { if sizeClass == .compact { settingsToolbar(showsSearch: false) } }
                #endif
        } detail: {
            VStack(spacing: 0) {
                accessory
                // The empty state is only as tall as its text: without this the banner above it sat in the middle (M-34, 2026-12-07).
                detail
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .toolbar { settingsToolbar(showsSearch: showsSearch) }
        }
        .sheet(item: $addServerRequest) { request in
            AddServerView(manager: manager, peerProvider: peerProvider, initialHost: request.host) { host, port in
                selection = .server(id: "\(host):\(port)")
            }
        }
        .onChange(of: OnboardingCenter.shared.addServerRequests) { _, _ in openRequestedAddServer() }
        .onAppear {
            followAppLaunch()
            openRequestedAddServer()
        }
        .onChange(of: manager.launchRequestID) { _, _ in followAppLaunch() }
        .alert(L10n.text("Could Not Open App"), isPresented: Binding(get: { manager.launchError != nil },
                                                                      set: { if !$0 { manager.launchError = nil } })) {
            Button(L10n.text("OK")) { manager.launchError = nil }
        } message: {
            Text(manager.launchError ?? "")
        }
        .onChange(of: selection) { _, item in connectIfSaved(item) }
    }

    /// The tutorial's "Add Server…" (`OnboardingCenter`), when this screen is the first to see it.
    private func openRequestedAddServer() {
        if OnboardingCenter.shared.takeAddServerRequest() { addServerRequest = AddServerRequest(host: "") }
    }

    /// Whether a saved server's windows are shown (the search field is for them).
    private var showsSearch: Bool {
        guard case .server(let id) = selection else { return false }
        return ServerEntry.all(in: manager).contains { $0.id == id }
    }

    /// The search field and the settings gear at the top right of the main screen: on every client the gear is right of the search
    /// field. The field is made here, not by `.searchable`, which the system always puts last in the toolbar.
    @ToolbarContentBuilder
    private func settingsToolbar(showsSearch: Bool) -> some ToolbarContent {
        if showsSearch {
            ToolbarItem(placement: .primaryAction) {
                MainSearchField(text: $searchText)
            }
        }
        ToolbarItemGroup(placement: .primaryAction) {
            if let toolbarExtra { toolbarExtra }
            settingsButton
        }
    }

    @ViewBuilder
    private var settingsButton: some View {
        #if os(macOS)
        SettingsLink {
            Image(systemName: "gearshape")
        }
        .help(L10n.text("Settings"))
        .accessibilityLabel(L10n.text("Settings"))
        #else
        if let openClientSettings {
            Button(action: openClientSettings) {
                Image(systemName: "gearshape")
            }
            .accessibilityLabel(L10n.text("Settings"))
        }
        #endif
    }

    @ViewBuilder
    private var detail: some View {
        switch selection {
        case .server(let id):
            if let entry = ServerEntry.all(in: manager).first(where: { $0.id == id }) {
                ServerDetailView(manager: manager, entry: entry, searchText: $searchText)
            } else {
                emptyState
            }
        case .peer(let dnsName):
            PeerDetailView(peer: peerProvider?.peers.first { $0.dnsName == dnsName }, dnsName: dnsName) {
                addServerRequest = AddServerRequest(host: dnsName)
            }
        case nil:
            emptyState
        }
    }

    private var emptyState: some View {
        ContentUnavailableView {
            Label(L10n.text("No Server Selected"), systemImage: "rectangle.on.rectangle")
        } description: {
            Text(L10n.text("Add a Mac or Windows PC running DeskMelt Server, or pick one in the sidebar."))
        } actions: {
            Button(L10n.text("Add Server…")) { addServerRequest = AddServerRequest(host: "") }
                .buttonStyle(.brand)
        }
    }

    private func followAppLaunch() {
        if let id = manager.launchServerID { selection = .server(id: id) }
    }

    /// Selecting a saved server connects to it, as long as its pairing code is known.
    private func connectIfSaved(_ item: SidebarItem?) {
        guard case .server(let id) = item, let entry = ServerEntry.all(in: manager).first(where: { $0.id == id }),
              entry.connection == nil, manager.servers.hasPairingCode(host: entry.host, port: entry.port) else { return }
        manager.connect(host: entry.host, port: entry.port)
    }
}

extension MainView where Accessory == EmptyView {
    public init(manager: ConnectionManager, peerProvider: (any PeerProvider)?) {
        self.init(manager: manager, peerProvider: peerProvider) { EmptyView() }
    }
}

enum SidebarItem: Hashable {
    case server(id: String)
    case peer(dnsName: String)
}

private struct AddServerRequest: Identifiable {
    var host: String
    var id: String { host }
}

/// A server in the sidebar: saved, connected, or both.
struct ServerEntry: Identifiable {
    var host: String
    var port: UInt16
    var name: String
    var saved: SavedServer?
    var connection: HostConnection?

    var id: String { "\(host):\(port)" }
    @MainActor var platform: ServerPlatform? { connection?.serverPlatform ?? saved?.serverPlatform }

    /// Saved servers (most recent first), then connections that are not saved yet (still connecting).
    @MainActor
    static func all(in manager: ConnectionManager) -> [ServerEntry] {
        var entries = manager.servers.servers.map { saved in
            let connection = manager.connection(host: saved.host, port: saved.port)
            return ServerEntry(host: saved.host, port: saved.port, name: connection?.serverName ?? saved.displayName,
                               saved: saved, connection: connection)
        }
        for connection in manager.connections where !entries.contains(where: { $0.host == connection.host && $0.port == connection.port }) {
            entries.append(ServerEntry(host: connection.host, port: connection.port, name: connection.displayName,
                                       saved: nil, connection: connection))
        }
        return entries
    }
}

// MARK: - Sidebar

private struct ServerSidebar: View {
    let manager: ConnectionManager
    let peerProvider: (any PeerProvider)?
    @Binding var selection: SidebarItem?
    let addServer: () -> Void

    var body: some View {
        List(selection: $selection) {
            Section(L10n.text("Servers")) {
                ForEach(ServerEntry.all(in: manager)) { entry in
                    ServerRow(entry: entry)
                        .tag(SidebarItem.server(id: entry.id))
                        .contextMenu { contextMenu(for: entry) }
                }
            }
            if let peerProvider {
                Section {
                    ForEach(unsavedPeers(peerProvider)) { peer in
                        PeerRow(peer: peer)
                            .tag(SidebarItem.peer(dnsName: peer.dnsName))
                    }
                    if let message = peerProvider.message {
                        Text(message).font(.caption).foregroundStyle(.secondary)
                    }
                } header: {
                    HStack {
                        Text("Tailnet")
                        Spacer()
                        Button {
                            peerProvider.refresh(port: TransportDefaults.serverPort)
                        } label: {
                            Image(systemName: "arrow.clockwise")
                        }
                        .buttonStyle(.borderless)
                        .disabled(peerProvider.isRefreshing)
                        .help(L10n.text("Look for Macs and Windows PCs on your tailnet"))
                    }
                }
            }
        }
        .listStyle(.sidebar)
        .safeAreaInset(edge: .bottom) {
            Button(action: addServer) {
                Label(L10n.text("Add Server"), systemImage: "plus")
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.brand)
            .padding(12)
        }
        .onAppear { peerProvider?.refresh(port: TransportDefaults.serverPort) }
    }

    /// Macs and Windows PCs on the tailnet that are not saved yet; those running DeskMelt Server first.
    private func unsavedPeers(_ provider: any PeerProvider) -> [DiscoveredPeer] {
        let saved = Set(manager.servers.servers.map(\.host))
        let unsaved = provider.peers.filter { !saved.contains($0.dnsName) }
        return unsaved.filter { $0.serverState == .available } + unsaved.filter { $0.serverState != .available }
    }

    @ViewBuilder
    private func contextMenu(for entry: ServerEntry) -> some View {
        // A connection that failed or closed is offered "Connect", as on Windows (G-58): there is nothing to disconnect.
        if let connection = entry.connection, !ConnectionManager.isDown(connection.state) {
            Button(L10n.text("Disconnect")) { manager.remove(connection) }
            if let isOn = connection.controlsElevatedWindows {
                Toggle(L10n.text("Control Administrator Windows"), isOn: Binding(get: { isOn }, set: { connection.setElevatedInput($0) }))
            }
        } else {
            Button(L10n.text("Connect")) { manager.connect(host: entry.host, port: entry.port) }
        }
        if let saved = entry.saved {
            Divider()
            Button(L10n.text("Forget Server"), role: .destructive) { manager.forget(saved) }
        }
    }
}

private struct ServerRow: View {
    let entry: ServerEntry

    var body: some View {
        HStack(spacing: 10) {
            ServerIcon(size: 28, platform: entry.platform)
            VStack(alignment: .leading, spacing: 1) {
                Text(entry.name).lineLimit(1)
                Text(verbatim: "\(entry.host):\(entry.port)").font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 4)
            ConnectionIndicator(connection: entry.connection)
        }
        .padding(.vertical, 2)
    }
}

private struct PeerRow: View {
    let peer: DiscoveredPeer

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "desktopcomputer")
                .frame(width: 28)
                .foregroundStyle(.secondary)
            Text(peer.name).lineLimit(1)
            Spacer(minLength: 4)
            StatusDot(color(peer.serverState))
        }
        .help(help(peer))
    }

    private func color(_ state: DiscoveredPeer.ServerState) -> Color {
        switch state {
        case .available: DeskMeltTheme.success
        case .checking: DeskMeltTheme.warning
        case .unavailable, .offline: .gray.opacity(0.5)
        }
    }

    private func help(_ peer: DiscoveredPeer) -> String {
        switch peer.serverState {
        case .available: L10n.text("\(peer.dnsName) — DeskMelt Server is running")
        case .checking: L10n.text("\(peer.dnsName) — checking…")
        case .unavailable: L10n.text("\(peer.dnsName) — DeskMelt Server is not running")
        case .offline: L10n.text("\(peer.dnsName) — offline")
        }
    }
}

/// The server's icon: a display on the brand gradient, showing the server's platform logo when known.
struct ServerIcon: View {
    let size: CGFloat
    var platform: ServerPlatform? = nil

    var body: some View {
        RoundedRectangle(cornerRadius: size * 0.2237)
            .fill(DeskMeltTheme.brandGradient)
            .frame(width: size, height: size)
            .overlay {
                Image(systemName: systemImageName)
                    .font(.system(size: size * 0.45, weight: .semibold))
                    .foregroundStyle(.white)
            }
    }

    private var systemImageName: String {
        switch platform {
        case .macOS: "apple.logo"
        case .windows: "square.grid.2x2.fill"
        case nil: "rectangle.on.rectangle"
        }
    }
}

/// Connection state as a dot, or a lock while the server's screen is locked.
struct ConnectionIndicator: View {
    let connection: HostConnection?

    var body: some View {
        if let connection, connection.state == .connected, connection.sessionState?.isScreenLocked == true {
            Image(systemName: "lock.fill")
                .font(.caption)
                .foregroundStyle(DeskMeltTheme.warning)
                .help(L10n.text("The remote machine is locked"))
        } else {
            StatusDot(color)
        }
    }

    private var color: Color {
        switch connection?.state {
        case .connected: DeskMeltTheme.success
        case .connecting, .reconnecting: DeskMeltTheme.warning
        case .failed: DeskMeltTheme.danger
        case .closed, nil: .gray.opacity(0.4)
        }
    }
}

// MARK: - Peer detail

private struct PeerDetailView: View {
    let peer: DiscoveredPeer?
    let dnsName: String
    let addServer: () -> Void

    var body: some View {
        ContentUnavailableView {
            Label(peer?.name ?? dnsName, systemImage: "desktopcomputer")
        } description: {
            Text(peer?.serverState == .available
                 ? L10n.text("DeskMelt Server is running on this machine. Connect with its pairing code, shown in the DeskMelt Server menu.")
                 : L10n.text("DeskMelt Server does not answer on this machine."))
        } actions: {
            Button(L10n.text("Connect…"), action: addServer)
                .buttonStyle(.brand)
                .disabled(peer?.serverState != .available)
        }
    }
}

/// The search field of the server's apps and windows, in the toolbar (⌘F focuses it): a magnifier, the field and a button that
/// clears it.
private struct MainSearchField: View {
    @Binding var text: String
    @FocusState private var isFocused: Bool
    @Environment(\.isMainScreenCovered) private var isCovered

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField(L10n.text("Search Apps and Windows"), text: $text)
                .textFieldStyle(.plain)
                .focused($isFocused)
                .disabled(isCovered)
                .autocorrectionDisabled()
                #if os(iOS)
                .textInputAutocapitalization(.never)
                #endif
            if !text.isEmpty {
                Button {
                    text = ""
                } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(L10n.text("Clear"))
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .frame(minWidth: 140, idealWidth: 300, maxWidth: 300)
        .background(.quaternary.opacity(0.6), in: Capsule())
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("MainSearchField")
        .background {
            // ⌘F, as the system's search field has it.
            Button("") { isFocused = true }
                .keyboardShortcut("f", modifiers: .command)
                .opacity(0)
                .accessibilityHidden(true)
        }
    }
}
