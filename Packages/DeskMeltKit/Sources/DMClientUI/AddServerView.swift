import DMClient
import DMLocalization
import DMTheme
import DMTransport
import SwiftUI

/// A camera view that reads QR codes, supplied by the platform (iOS: VisionKit). `make` gets the scanned text each time a
/// code is read and shows the camera; the host view dismisses it. Without one, AddServerView offers no scanning.
public struct QRScanner {
    public var make: (_ onScan: @escaping (String) -> Void) -> AnyView

    public init(make: @escaping (_ onScan: @escaping (String) -> Void) -> AnyView) {
        self.make = make
    }
}

extension EnvironmentValues {
    @Entry public var qrScanner: QRScanner?
}

/// Adds a server by host name (or a Mac picked from the tailnet), port and the six digits "Pair with Code" shows on the
/// server (G-94), or its pairing code.
struct AddServerView: View {
    let manager: ConnectionManager
    let peerProvider: (any PeerProvider)?
    let onConnect: (String, UInt16) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.qrScanner) private var qrScanner
    @State private var isScanning = false
    @State private var host: String
    @State private var port = Int(TransportDefaults.serverPort)
    @State private var pairingCode = ""
    @State private var shortCode = ""
    /// The sixteen-character pairing code instead of the six boxes.
    @State private var usesPairingCode = false
    /// The six boxes take the focus when they appear: the host was filled in already, or the user switched to them.
    @State private var focusesCode: Bool
    /// One of the text fields, or the six boxes, has the focus.
    @FocusState private var isFieldFocused: Bool
    @State private var isCodeFocused = false
    @State private var height: CGFloat = .infinity

    init(manager: ConnectionManager, peerProvider: (any PeerProvider)?, initialHost: String,
         onConnect: @escaping (String, UInt16) -> Void) {
        self.manager = manager
        self.peerProvider = peerProvider
        self.onConnect = onConnect
        _host = State(initialValue: initialHost)
        _focusesCode = State(initialValue: !initialHost.isEmpty)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !givesRoomToFields {
                header
                Divider()
                if qrScanner != nil { scanButton }
            }
            Form {
                TextField(L10n.text("Host"), text: $host, prompt: Text(L10n.text("Tailscale host name or IP")))
                    .focused($isFieldFocused)
                TextField(L10n.text("Port"), value: $port, format: .number.grouping(.never))
                    .focused($isFieldFocused)
                if usesPairingCode {
                    TextField(L10n.text("Pairing Code"), text: $pairingCode, prompt: Text(pairingCodePrompt))
                        .font(.body.monospaced())
                        .focused($isFieldFocused)
                } else {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(L10n.text("Code"))
                        OneTimeCodeField(digits: $shortCode, focusesOnAppear: focusesCode) { isCodeFocused = $0 }
                            .frame(maxWidth: .infinity)
                        if hasSavedCode {
                            Text(L10n.text("Leave it empty to use the saved pairing code."))
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                Button(usesPairingCode ? L10n.text("Enter the Six-Digit Code") : L10n.text("Enter the Pairing Code (16 Characters)")) {
                    usesPairingCode.toggle()
                    focusesCode = true
                }
                .buttonStyle(.borderless)
                .font(.callout)
                .accessibilityIdentifier("AddServerCodeKind")
            }
            .formStyle(.grouped)
            .scrollsUnderTheKeyboard()
            // A pairing link pasted into the host field fills in the three fields, as on Windows (G-58).
            .onChange(of: host) { _, text in
                guard let link = PairingLink(text) else { return }
                host = link.host
                port = Int(link.port)
                pairingCode = link.code
                usesPairingCode = true
            }
            peers
            Divider()
            HStack {
                Spacer()
                Button(L10n.text("Cancel"), role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button(L10n.text("Connect"), action: connect)
                    .buttonStyle(.brand)
                    .keyboardShortcut(.defaultAction)
                    .disabled(!canConnect)
            }
            .padding(16)
        }
        .sheetWidth()
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
        .animation(.default, value: givesRoomToFields)
        .fullScreenCoverIfAvailable(isPresented: $isScanning) {
            if let qrScanner { QRScanSheet(scanner: qrScanner, onLink: connect(to:)) }
        }
    }

    /// An iPhone's on-screen keyboard leaves room for the fields or for the header and the QR button, not for both: the
    /// header goes while something is typed (I-70). The Mac has no such keyboard.
    private var givesRoomToFields: Bool {
        #if os(iOS)
        (isFieldFocused || isCodeFocused) && height < 600
        #else
        false
        #endif
    }

    private var scanButton: some View {
        Button { isScanning = true } label: {
            Label(L10n.text("Scan QR Code"), systemImage: "qrcode.viewfinder")
                .frame(maxWidth: .infinity)
        }
        .buttonStyle(.brand)
        .padding([.horizontal, .top], 20)
    }

    private var header: some View {
        HStack(spacing: 14) {
            ServerIcon(size: 44)
            VStack(alignment: .leading, spacing: 2) {
                Text(L10n.text("Add Server")).font(.title3.weight(.semibold))
                Text(L10n.text("Open “Pair with Code” in DeskMelt Server on the remote machine and enter the six digits, or copy its pairing code."))
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(20)
    }

    @ViewBuilder
    private var peers: some View {
        let available = availablePeers
        if !available.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                Text(L10n.text("On your tailnet")).font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(available) { peer in
                            PeerChip(peer: peer, isSelected: host == peer.dnsName) { host = peer.dnsName }
                        }
                    }
                }
            }
            .padding(.horizontal, 20)
            .padding(.bottom, 12)
        }
    }

    private var trimmedHost: String { host.trimmingCharacters(in: .whitespaces) }

    private var pairingCodePrompt: String { hasSavedCode ? L10n.text("Saved") : "XXXX-XXXX-XXXX-XXXX" }

    private var hasSavedCode: Bool {
        guard let port = UInt16(exactly: port) else { return false }
        return manager.servers.hasPairingCode(host: trimmedHost, port: port)
    }

    private var canConnect: Bool {
        guard !trimmedHost.isEmpty, UInt16(exactly: port) != nil else { return false }
        if usesPairingCode { return !pairingCode.isEmpty || hasSavedCode }
        return shortCode.count == OneTimeCodeField.length || (shortCode.isEmpty && hasSavedCode)
    }

    /// What the hello carries: the pairing code, the six digits, or nothing for the saved code.
    private var enteredCode: String {
        usesPairingCode ? pairingCode.trimmingCharacters(in: .whitespaces) : shortCode
    }

    private var availablePeers: [DiscoveredPeer] {
        peerProvider?.peers.filter { $0.serverState == .available } ?? []
    }

    private func connect() {
        guard let port = UInt16(exactly: port), !trimmedHost.isEmpty else { return }
        connect(host: trimmedHost, port: port, pairingCode: enteredCode)
    }

    /// The QR code of the server's menu has everything: connect at once, as if the fields had been filled in.
    private func connect(to link: PairingLink) {
        connect(host: link.host, port: link.port, pairingCode: link.code)
    }

    private func connect(host: String, port: UInt16, pairingCode: String) {
        manager.connect(host: host, port: port, pairingCode: pairingCode)
        onConnect(host, port)
        dismiss()
    }
}

private struct PeerChip: View {
    let peer: DiscoveredPeer
    let isSelected: Bool
    let select: () -> Void

    var body: some View {
        Button(action: select) {
            Label(peer.name, systemImage: "desktopcomputer")
        }
        .buttonStyle(.bordered)
        .tint(isSelected ? DeskMeltTheme.brand : Color.secondary)
    }
}

/// The camera with a Cancel button; goes away with the sheet once a DeskMelt code is read, and says so when another code is shown.
private struct QRScanSheet: View {
    let scanner: QRScanner
    let onLink: (PairingLink) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var isUnknownCode = false

    var body: some View {
        ZStack(alignment: .bottom) {
            scanner.make { text in
                if let link = PairingLink(text) {
                    // Connecting dismisses the whole sheet, camera included.
                    onLink(link)
                } else {
                    isUnknownCode = true
                }
            }
            .ignoresSafeArea()
            VStack(spacing: 12) {
                if isUnknownCode {
                    Text(L10n.text("This is not a DeskMelt QR code."))
                        .font(.callout)
                        .padding(10)
                        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.medium))
                }
                Button(L10n.text("Cancel"), role: .cancel) { dismiss() }
                    .buttonStyle(.borderedProminent)
                    .tint(.gray)
            }
            .padding(.bottom, 32)
        }
    }
}

private extension View {
    /// The Mac sheet is a fixed 460 pt wide; on iOS it takes the width of the sheet, which an iPhone in portrait has
    /// less than 460 pt of.
    @ViewBuilder
    func sheetWidth() -> some View {
        #if os(iOS)
        frame(maxWidth: 460)
        #else
        frame(width: 460)
        #endif
    }

    /// The Mac sheet shows the whole form; on iOS the on-screen keyboard can cover its end, so it scrolls, and a drag
    /// down puts the keyboard away (the number pad of the six boxes has no Return).
    @ViewBuilder
    func scrollsUnderTheKeyboard() -> some View {
        #if os(iOS)
        scrollBounceBehavior(.basedOnSize).scrollDismissesKeyboard(.interactively)
        #else
        scrollDisabled(true)
        #endif
    }

    /// iOS covers the whole screen with the camera; the Mac has no scanner, so this never presents there.
    @ViewBuilder
    func fullScreenCoverIfAvailable(isPresented: Binding<Bool>, @ViewBuilder content: @escaping () -> some View) -> some View {
        #if os(iOS)
        fullScreenCover(isPresented: isPresented, content: content)
        #else
        sheet(isPresented: isPresented, content: content)
        #endif
    }
}
