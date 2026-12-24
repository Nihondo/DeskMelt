import DMClient
import DMLocalization
import DMTheme
import SwiftUI

extension EnvironmentValues {
    /// Opens the welcome tutorial (Settings › General's "Show Tutorial…"); set by the app that shows it.
    @Entry public var showWelcome: (() -> Void)?
}

/// Requests that come from outside the main screen (the tutorial's "Add Server…"), for `MainView` to act on.
@MainActor @Observable
public final class OnboardingCenter {
    public static let shared = OnboardingCenter()
    /// Counts the requests for "Add Server…": `MainView` opens the sheet when it changes.
    public private(set) var addServerRequests = 0
    /// Whether the tutorial is on screen (the Mac's window): the main screen's one-time hints wait until it has gone.
    public var isWelcomeShown = false
    /// A request no main screen has taken yet: on the Mac the server window may open with the request, after the count
    /// changed, so a `MainView` that appears takes it too.
    @ObservationIgnored private var isAddServerPending = false

    public func requestAddServer() {
        isAddServerPending = true
        addServerRequests += 1
    }

    /// True once per request, for the main screen that opens the sheet.
    public func takeAddServerRequest() -> Bool {
        defer { isAddServerPending = false }
        return isAddServerPending
    }
}

/// The welcome tutorial (G-76, I-53): four pages that say what DeskMelt does, how a server is installed and added, and how
/// a window is opened here, and on the stage a fifth with a picture of the toolbar's buttons (G-80, I-55). It opens at launch while `ClientSettings.showsWelcomeOnLaunch` is true (`OnboardingRule`), and
/// from the DeskMelt menu, the stage's "…" menu and Settings › General at any time. Every page has "Don't show this again".
public struct WelcomeView: View {
    /// How this client shows remote windows: as windows of their own (Mac) or one at a time on the stage (iPad, iPhone).
    public enum Style: Sendable {
        case windows, stage
    }

    private let style: Style
    private let showsAgainAtLaunch: Bool
    private let onAddServer: () -> Void
    private let onClose: (_ showsAgainAtLaunch: Bool) -> Void
    private let onPreferenceChange: ((_ showsAgainAtLaunch: Bool) -> Void)?
    @State private var page = 0
    @State private var isDontShowAgainChecked: Bool

    /// `onClose` is told whether the tutorial still opens at launch; `onAddServer` closes it and opens "Add Server…".
    /// `onPreferenceChange` hears each change of "Don't show this again" at once, for a window that its close button can
    /// shut without `onClose` (the Mac's).
    public init(style: Style, showsAgainAtLaunch: Bool, onAddServer: @escaping () -> Void,
                onClose: @escaping (_ showsAgainAtLaunch: Bool) -> Void,
                onPreferenceChange: ((_ showsAgainAtLaunch: Bool) -> Void)? = nil) {
        self.style = style
        self.showsAgainAtLaunch = showsAgainAtLaunch
        self.onAddServer = onAddServer
        self.onClose = onClose
        self.onPreferenceChange = onPreferenceChange
        _isDontShowAgainChecked = State(initialValue: !showsAgainAtLaunch)
    }

    private struct Page {
        /// An SF Symbol on the brand gradient; nil shows the app icon (the first page).
        let symbol: String?
        let title: String
        let text: String
        /// Buttons drawn under the text with their names (the stage's toolbar page).
        var legend: [(symbol: String, name: String)] = []
    }

    private var pages: [Page] {
        // The desktop clients read no QR code (the iPad, iPhone and Android do) and list the tailnet's servers in the sidebar.
        var pages = [Page(symbol: nil, title: L10n.text("Welcome to DeskMelt"),
              text: style == .windows
                ? L10n.text("The windows of another Mac or Windows PC appear here, and you use their apps as if they ran on this device.")
                : L10n.text("The windows of a Mac or Windows PC appear here, and you use their apps as if they ran on this device.")),
         Page(symbol: "server.rack", title: L10n.text("Install DeskMelt Server"),
              text: L10n.text("Install DeskMelt Server on the Mac or PC whose windows you want, and sign both devices in to the same Tailscale network (tailnet).")),
         style == .windows
            ? Page(symbol: "key.horizontal", title: L10n.text("Add the Server"),
                   text: L10n.text("DeskMelt Server shows a pairing code in its menu bar menu (Mac) or its notification-area panel (Windows). Choose Add Server… here and enter the code. A server that is running on your tailnet is also listed in the sidebar, where you can select it."))
            : Page(symbol: "qrcode", title: L10n.text("Add the Server"),
                   text: L10n.text("DeskMelt Server shows a pairing code and a QR code in its menu bar menu (Mac) or its notification-area panel (Windows). Choose Add Server… here and enter the code, or scan the QR code.")),
         style == .windows
            ? Page(symbol: "macwindow.badge.plus", title: L10n.text("Open Windows"),
                   text: L10n.text("Click a window in the server's list to open it here as a window of its own. The menu bar shows the app's menus and the DeskMelt menu, and the remote apps you open also appear in the Dock and ⌘Tab."))
            : Page(symbol: "hand.tap", title: L10n.text("Open Windows"),
                   text: L10n.text("Tap a window in the server's list to show it on the stage. Tap to click, drag one finger to scroll, and touch and hold to right-click."))]
        if style == .stage {
            pages.append(Page(symbol: "menubar.rectangle", title: L10n.text("Toolbar"),
                              text: L10n.text("The toolbar's buttons switch windows and change how keys and touches work. You can hide the toolbar from the menu of the button at its right end, and bring it back with the handle at the top edge."),
                              legend: ShortcutSheetSection.toolbarButtons.map { ($0.symbol, $0.name) }))
        }
        return pages
    }

    #if os(iOS)
    /// Compact on an iPhone held sideways: the page leaves its picture out, so that the text has the room.
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    private var isCompactHeight: Bool { verticalSizeClass == .compact }
    #else
    private var isCompactHeight: Bool { false }
    #endif

    public var body: some View {
        VStack(spacing: isCompactHeight ? 12 : 20) {
            // The page fills the room above the buttons, centred; when it is taller than that room (an iPhone held
            // sideways, the toolbar page) it scrolls, and the buttons and "Don't show this again" stay in sight under it.
            ViewThatFits(in: .vertical) {
                pageContent
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                ScrollView {
                    pageContent
                        .frame(maxWidth: .infinity)
                }
                .scrollBounceBehavior(.basedOnSize)
            }
            buttons
            Toggle(L10n.text("Don't show this again"), isOn: $isDontShowAgainChecked)
                #if os(macOS)
                .toggleStyle(.checkbox)
                #endif
                .accessibilityIdentifier("WelcomeDontShowAgain")
        }
        .padding(isCompactHeight ? 20 : 28)
        #if os(macOS)
        .frame(width: 520, height: 460)
        #endif
        .animation(DeskMeltTheme.animation, value: page)
        .onChange(of: isDontShowAgainChecked) { _, isChecked in onPreferenceChange?(!isChecked) }
    }

    /// The page's picture, heading, text, the toolbar's legend and the page dots: everything above the buttons.
    private var pageContent: some View {
        let item = pages[page]
        return VStack(spacing: isCompactHeight ? 12 : 20) {
            if !isCompactHeight {
                Group {
                    if let symbol = item.symbol {
                        ZStack {
                            RoundedRectangle(cornerRadius: 24, style: .continuous)
                                .fill(DeskMeltTheme.brandGradient)
                                .frame(width: 120, height: 120)
                            Image(systemName: symbol)
                                .font(.system(size: 52, weight: .medium))
                                .foregroundStyle(.white)
                        }
                    } else {
                        AppIconView(size: 120)
                    }
                }
                .accessibilityHidden(true)
            }
            Text(item.title)
                .font(.title2.bold())
                .multilineTextAlignment(.center)
                .accessibilityIdentifier("WelcomeTitle")
            Text(item.text)
                .font(.body)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: 420)
            if !item.legend.isEmpty {
                legend(item.legend)
            }
            HStack(spacing: 8) {
                ForEach(pages.indices, id: \.self) { index in
                    Circle()
                        .fill(index == page ? DeskMeltTheme.brand : Color.secondary.opacity(0.3))
                        .frame(width: 7, height: 7)
                }
            }
            .accessibilityElement()
            .accessibilityLabel(L10n.text("Page \(page + 1) of \(pages.count)"))
        }
    }

    /// The toolbar's buttons in a band, each with its name under it: four to a row, so that a phone has room for them.
    private func legend(_ items: [(symbol: String, name: String)]) -> some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 6, alignment: .top), count: 4), spacing: 10) {
            ForEach(items, id: \.symbol) { item in
                VStack(spacing: 4) {
                    Image(systemName: item.symbol)
                        .font(.title3)
                        .foregroundStyle(DeskMeltTheme.brand)
                        .frame(height: 26)
                    Text(item.name)
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                        .lineLimit(2)
                        .minimumScaleFactor(0.8)
                }
                .accessibilityElement(children: .combine)
            }
        }
        .padding(12)
        .frame(maxWidth: 420)
        .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.card, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("WelcomeToolbarPicture")
    }

    @ViewBuilder
    private var buttons: some View {
        HStack(spacing: 12) {
            if page > 0 {
                Button(L10n.text("Back")) { page -= 1 }
                    .accessibilityIdentifier("WelcomeBack")
            } else {
                Button(L10n.text("Close")) { onClose(!isDontShowAgainChecked) }
                    .keyboardShortcut(.cancelAction)
                    .accessibilityIdentifier("WelcomeClose")
            }
            Spacer()
            if page < pages.count - 1 {
                Button(L10n.text("Next")) { page += 1 }
                    .buttonStyle(.brand)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("WelcomeNext")
            } else {
                Button(L10n.text("Close")) { onClose(!isDontShowAgainChecked) }
                    .accessibilityIdentifier("WelcomeFinish")
                Button(L10n.text("Add Server…")) {
                    onClose(!isDontShowAgainChecked)
                    onAddServer()
                }
                .buttonStyle(.brand)
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("WelcomeAddServer")
            }
        }
    }
}
