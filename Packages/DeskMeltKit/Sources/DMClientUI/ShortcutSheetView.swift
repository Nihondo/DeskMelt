import DMLocalization
import DMTheme
import SwiftUI

/// One group of the shortcut sheet: what to press (or which gesture or button) and what it does.
public struct ShortcutSheetSection: Identifiable, Sendable {
    public struct Row: Identifiable, Sendable {
        public let keys: String
        public let action: String
        /// The SF Symbol of the button the row names (the stage's toolbar, the key palette); nil for keys and gestures.
        public let symbol: String?
        /// The keys as key caps, one group per shortcut (as the settings' shortcut rows draw them); empty when the row names a
        /// gesture or a button. `keys` stays the row's spoken text.
        public let caps: [[String]]
        public var id: String { keys + "\u{1F}" + action }

        public init(keys: String, action: String, symbol: String? = nil, caps: [[String]] = []) {
            self.keys = keys
            self.action = action
            self.symbol = symbol
            self.caps = caps
        }
    }

    public let title: String
    public let rows: [Row]
    public var id: String { title }

    public init(title: String, rows: [Row]) {
        self.title = title
        self.rows = rows
    }

    /// The stage's gestures for each touch mode, its toolbar's buttons and the key palette's parts (iPad, iPhone; Android
    /// shows the same with its own icons, G-80 / I-55).
    public static var stageGestures: [ShortcutSheetSection] {
        [ShortcutSheetSection(title: L10n.text("Touch"), rows: [
            Row(keys: L10n.text("Tap"), action: L10n.text("Click where the finger is")),
            Row(keys: L10n.text("Drag one finger"), action: L10n.text("Scroll")),
            Row(keys: L10n.text("Touch and hold, then lift"), action: L10n.text("Right-click")),
            Row(keys: L10n.text("Tap with two fingers"), action: L10n.text("Right-click")),
            Row(keys: L10n.text("Touch and hold, then move"), action: L10n.text("Drag")),
            Row(keys: L10n.text("Pinch"), action: L10n.text("Zoom in or out")),
            Row(keys: L10n.text("Drag two fingers"), action: L10n.text("Move the zoomed-in view")),
            Row(keys: L10n.text("Swipe up with three fingers"), action: L10n.text("Show the server's widgets")),
         ]),
         ShortcutSheetSection(title: L10n.text("Trackpad"), rows: [
            Row(keys: L10n.text("Drag one finger"), action: L10n.text("Move the cursor")),
            Row(keys: L10n.text("Tap"), action: L10n.text("Click at the cursor")),
            Row(keys: L10n.text("Tap, then drag"), action: L10n.text("Drag")),
            Row(keys: L10n.text("Touch and hold, then lift"), action: L10n.text("Right-click at the cursor")),
            Row(keys: L10n.text("Tap with two fingers"), action: L10n.text("Right-click at the cursor")),
            Row(keys: L10n.text("Drag two fingers"), action: L10n.text("Scroll")),
            Row(keys: L10n.text("Swipe up with three fingers"), action: L10n.text("Show the server's widgets")),
            Row(keys: L10n.text("Mouse or trackpad"), action: L10n.text("Works where it points, in either mode")),
         ]),
         ShortcutSheetSection(title: L10n.text("Toolbar"), rows: toolbarButtons.map {
            Row(keys: $0.name, action: $0.action, symbol: $0.symbol)
         }),
         ShortcutSheetSection(title: L10n.text("Key palette"), rows: [
            Row(keys: L10n.text("Palette keys"), action: L10n.text("Send keys the on-screen keyboard doesn't have"), symbol: "keyboard"),
            Row(keys: "⌃ ⌥ ⇧ ⌘", action: L10n.text("Sent with the next key you tap"), symbol: "command", caps: [["⌃", "⌥", "⇧", "⌘"]]),
            Row(keys: L10n.text("Key Presets"), action: L10n.text("Switch presets and float the palette"), symbol: "keyboard.badge.ellipsis"),
            Row(keys: L10n.text("Handle"), action: L10n.text("Move the floating palette"), symbol: "capsule.portrait"),
            Row(keys: "", action: L10n.text("Fold the floating palette"), symbol: "chevron.down.circle.fill"),
         ])]
    }

    /// The stage's toolbar from left to right, and the handle that brings it back: the list's section and the tutorial's
    /// picture (`WelcomeView`) use the same names and symbols.
    public static var toolbarButtons: [(symbol: String, name: String, action: String)] {
        [("sidebar.left", L10n.text("Servers"), L10n.text("Back to the server list")),
         ("macwindow.on.rectangle", L10n.text("Windows"), L10n.text("Switch to another window")),
         ("filemenu.and.selection", L10n.text("Menus"), L10n.text("Open the remote app's menus")),
         ("doc.on.clipboard", L10n.text("Paste"), L10n.text("Paste what this device copied into the remote window")),
         ("keyboard", L10n.text("Keyboard"), L10n.text("Start or stop typing with this device's keyboard"))]
            + keyboardTrackpadButton +
        [("gamecontroller", L10n.text("On-Screen Game Pad"), L10n.text("Show or hide the on-screen game pad")),
         ("hand.point.up.left", L10n.text("Touch"), L10n.text("Tap to switch between Touch and Trackpad; touch and hold to choose one for this app")),
         ("ellipsis.circle", L10n.text("Window Options"), L10n.text("The window's commands, settings and this list")),
         ("chevron.up", L10n.text("Hide Toolbar"), L10n.text("Hide the toolbar to give the window more room")),
         ("xmark", L10n.text("Stop Viewing Window"), L10n.text("Stop viewing; the window stays open on the remote machine")),
         ("chevron.compact.down", L10n.text("Handle at the top edge"), L10n.text("Bring back the hidden toolbar"))]
    }

    /// Only an iPad has the room for two halves.
    private static var keyboardTrackpadButton: [(symbol: String, name: String, action: String)] {
        #if os(iOS)
        guard UIDevice.current.userInterfaceIdiom == .pad else { return [] }
        #endif
        return [(ButtonPicture.keyboardTrackpad, L10n.text("Keyboard and Trackpad"),
                 L10n.text("Start or stop Handheld Mode: a keyboard and a trackpad in the lower half"))]
    }
}

/// The shortcut sheet (G-76, I-53): every shortcut or gesture on one screen, made from the definitions the app already has
/// (the Mac's DeskMelt menu, the stage's gestures). Opened from the DeskMelt menu, the stage's "…" menu and the hints.
/// Its height follows its rows up to `maxHeight`, past which the list scrolls (G-80).
public struct ShortcutSheetView: View {
    private let sections: [ShortcutSheetSection]
    private let title: String
    private let maxHeight: CGFloat
    private let onClose: () -> Void
    /// The height the rows need, measured once they are laid out. On the Mac it is the rows' stack inside a scroll view, never
    /// the scroll view itself: a macOS `List` (a table view) stretches its content to the window, so measuring it and sizing the
    /// window from the result grew the window a point per pass until AppKit threw (300 layout passes, a crash, 2026-12-05).
    @State private var neededHeight: CGFloat?

    #if os(macOS)
    public static let defaultMaxHeight: CGFloat = 520
    #else
    /// A form sheet's own height on an iPad.
    public static let defaultMaxHeight: CGFloat = 620
    #endif

    /// The sheet's title on this kind of client: the iPad's and iPhone's lists gestures and the stage's buttons.
    public static var title: String {
        #if os(macOS)
        L10n.text("Shortcuts")
        #else
        L10n.text("Gestures & Buttons")
        #endif
    }

    public init(sections: [ShortcutSheetSection], title: String = ShortcutSheetView.title,
                maxHeight: CGFloat = ShortcutSheetView.defaultMaxHeight, onClose: @escaping () -> Void) {
        self.sections = sections
        self.title = title
        self.maxHeight = maxHeight
        self.onClose = onClose
    }

    /// The sheet's height: what the rows need, but never more than `maxHeight` (and `maxHeight` until measured).
    private var height: CGFloat { min(neededHeight ?? maxHeight, maxHeight) }

    public var body: some View {
        NavigationStack {
            rows
                .navigationTitle(title)
                #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
                #endif
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button(L10n.text("Done"), action: onClose)
                            .accessibilityIdentifier("ShortcutSheetDone")
                    }
                }
        }
        #if os(macOS)
        .frame(width: 520, height: height)
        #else
        // An iPad's form sheet fits the rows; an iPhone's sheet stops at their height, or is a full sheet when they need more.
        .frame(idealHeight: height)
        .presentationSizing(.form.fitted(horizontal: false, vertical: true))
        .presentationDetents([(neededHeight ?? .infinity) < maxHeight ? .height(height) : .large])
        #endif
        .accessibilityIdentifier("ShortcutSheet")
    }

    #if os(macOS)
    /// The Mac's rows: grouped boxes in a scroll view, whose stack's own height does not depend on the window's.
    private var rows: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                ForEach(sections) { section in
                    VStack(alignment: .leading, spacing: 6) {
                        Text(section.title)
                            .font(.headline)
                            .foregroundStyle(.secondary)
                        VStack(spacing: 0) {
                            ForEach(Array(section.rows.enumerated()), id: \.element.id) { index, row in
                                if index > 0 { Divider() }
                                rowContent(row)
                                    .padding(.vertical, 7)
                                    .padding(.horizontal, 12)
                            }
                        }
                        .background(.quinary, in: RoundedRectangle(cornerRadius: 8))
                    }
                }
            }
            .padding(20)
            .onGeometryChange(for: CGFloat.self) { $0.size.height.rounded(.up) } action: { neededHeight = $0 }
        }
    }
    #else
    /// The iPad's and iPhone's rows: a list, whose content size is its rows' height.
    private var rows: some View {
        List {
            ForEach(sections) { section in
                Section(section.title) {
                    ForEach(section.rows) { row in rowContent(row) }
                }
            }
        }
        .onScrollGeometryChange(for: CGFloat.self) { geometry in
            (geometry.contentSize.height + geometry.contentInsets.top + geometry.contentInsets.bottom).rounded(.up)
        } action: { _, needed in
            neededHeight = needed
        }
    }
    #endif

    /// A row: what it names (an icon and the action) on the leading side, the keys or the gesture on the trailing side.
    @ViewBuilder
    private func rowContent(_ row: ShortcutSheetSection.Row) -> some View {
        #if os(macOS)
        // Outside a `Form` or `List`, `LabeledContent` centres its two parts.
        HStack(spacing: 12) {
            rowLabel(row)
            Spacer(minLength: 0)
            rowValue(row)
        }
        #else
        LabeledContent {
            rowValue(row)
        } label: {
            rowLabel(row)
        }
        #endif
    }

    @ViewBuilder
    private func rowLabel(_ row: ShortcutSheetSection.Row) -> some View {
        if let symbol = row.symbol {
            Label {
                Text(row.action)
            } icon: {
                ButtonPicture(symbol: symbol).foregroundStyle(DeskMeltTheme.brand)
            }
        } else {
            Text(row.action)
        }
    }

    /// The keys as key caps (as the settings' shortcut rows draw them), or the gesture's or button's name.
    @ViewBuilder
    private func rowValue(_ row: ShortcutSheetSection.Row) -> some View {
        if row.caps.isEmpty {
            Text(row.keys)
                .font(row.symbol == nil ? .body.monospaced() : .body)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.trailing)
        } else {
            HStack(spacing: 6) {
                ForEach(Array(row.caps.enumerated()), id: \.offset) { _, group in
                    HStack(spacing: 2) {
                        ForEach(Array(group.enumerated()), id: \.offset) { _, cap in
                            KeyCapView(title: cap, width: nil, isCompact: true)
                        }
                    }
                }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(row.keys)
        }
    }
}
