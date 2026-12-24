import DMClient
import DMLocalization
import DMProtocol
import SwiftUI

/// The remote app's menus as a strip of titles, for an iPad without the system menu bar. Each title opens its menu in
/// a popover; opening a menu asks the server for its current state, and the list follows the answer.
public struct RemoteMenuBarView: View {
    private let model: RemoteMenuModel

    public init(model: RemoteMenuModel) {
        self.model = model
    }

    public var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 0) {
                ForEach(Array(model.menus.enumerated()), id: \.offset) { offset, menu in
                    TopLevelMenu(model: model, menu: menu, isAppMenu: offset == 0)
                }
            }
            .padding(.horizontal, 8)
        }
        .frame(height: 32)
    }
}

/// The remote app's menus behind one button named after the app, where a strip does not fit (iPhone) or the system
/// menu bar shows them already (iPadOS 26 and later).
public struct RemoteMenuButton: View {
    private let model: RemoteMenuModel
    @State private var isPresented = false

    public init(model: RemoteMenuModel) {
        self.model = model
    }

    public var body: some View {
        Button {
            isPresented = true
        } label: {
            Label(L10n.text("Menus"), systemImage: "filemenu.and.selection")
                #if os(iOS)
                .frame(minWidth: 44, minHeight: 44)
                #endif
        }
        .disabled(model.menus.isEmpty)
        .popover(isPresented: $isPresented) {
            NavigationStack {
                RemoteMenuList(model: model, path: [], dismiss: { isPresented = false })
                    .navigationTitle(model.menus.first?.title ?? "")
                    .navigationBarTitleDisplayModeInline()
                    .navigationDestination(for: [MenuPathElement].self) { path in
                        RemoteMenuList(model: model, path: path, dismiss: { isPresented = false })
                            .navigationTitle(path.last?.title ?? "")
                            .navigationBarTitleDisplayModeInline()
                    }
            }
            .frame(minWidth: 320, minHeight: 420)
            .presentationCompactAdaptation(.sheet)
        }
        .onChange(of: isPresented) { _, presented in
            if !presented { model.closeOpened() }
        }
    }
}

private struct TopLevelMenu: View {
    let model: RemoteMenuModel
    let menu: RemoteMenuItem
    let isAppMenu: Bool
    @State private var isPresented = false

    var body: some View {
        Button {
            isPresented = true
        } label: {
            Text(menu.title)
                .font(isAppMenu ? .subheadline.weight(.bold) : .subheadline)
                .padding(.horizontal, 10)
                .frame(maxHeight: .infinity)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .popover(isPresented: $isPresented) {
            NavigationStack {
                RemoteMenuList(model: model, path: menu.path(in: []), dismiss: { isPresented = false })
                    .navigationTitle(menu.title)
                    .navigationBarTitleDisplayModeInline()
                    .navigationDestination(for: [MenuPathElement].self) { path in
                        RemoteMenuList(model: model, path: path, dismiss: { isPresented = false })
                            .navigationTitle(path.last?.title ?? "")
                            .navigationBarTitleDisplayModeInline()
                    }
            }
            .frame(minWidth: 300, minHeight: 360)
            .presentationCompactAdaptation(.sheet)
        }
        .onChange(of: isPresented) { _, presented in
            if !presented { model.closeOpened() }
        }
    }
}

/// The items of the menu at `path`: submenus open further in, other items are pressed on the server. Laid out like a
/// menu: compact rows without lines between them, a thin line where the menu has a separator.
struct RemoteMenuList: View {
    let model: RemoteMenuModel
    let path: [MenuPathElement]
    let dismiss: () -> Void
    @State private var isLoading = false

    var body: some View {
        List {
            ForEach(Array(model.items(at: path).enumerated()), id: \.offset) { _, item in
                row(item)
                    .listRowSeparator(.hidden)
            }
        }
        .listStyle(.plain)
        // Rows as high as their content, so that a separator is a line rather than an empty row.
        .environment(\.defaultMinListRowHeight, 1)
        .overlay {
            if isLoading, model.items(at: path).isEmpty { ProgressView() }
        }
        .onAppear {
            if path.isEmpty {
                model.closeOpened()
            } else {
                // The same way as the iPad's menu bar: one menu asked for at a time, the remote one closed after the answer.
                isLoading = true
                model.load(path) { isLoading = false }
            }
        }
    }

    private static let itemInsets = EdgeInsets(top: 9, leading: 16, bottom: 9, trailing: 16)

    @ViewBuilder
    private func row(_ item: RemoteMenuItem) -> some View {
        if item.isSeparator {
            // A Divider in a list row is drawn vertically.
            Rectangle()
                .fill(.separator)
                .frame(height: 1)
                .listRowInsets(EdgeInsets(top: 5, leading: 16, bottom: 5, trailing: 16))
                .accessibilityHidden(true)
        } else if item.children != nil {
            NavigationLink(value: item.path(in: path)) {
                ItemLabel(item: item)
            }
            .disabled(!item.isEnabled)
            .listRowInsets(Self.itemInsets)
        } else {
            Button {
                model.press(item.path(in: path))
                dismiss()
            } label: {
                ItemLabel(item: item)
            }
            .disabled(!item.isEnabled)
            .listRowInsets(Self.itemInsets)
        }
    }
}

private struct ItemLabel: View {
    let item: RemoteMenuItem

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "checkmark")
                .font(.caption.weight(.semibold))
                .opacity(item.isChecked ? 1 : 0)
            Text(item.title)
            Spacer(minLength: 12)
            if let shortcut = item.shortcutDescription {
                Text(shortcut)
                    .font(.callout.monospaced())
                    .foregroundStyle(.secondary)
            }
        }
        .foregroundStyle(item.isEnabled ? .primary : .secondary)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(item.title))
        .accessibilityValue(Text(item.shortcutDescription ?? ""))
        .accessibilityAddTraits(item.isChecked ? .isSelected : [])
    }
}

private extension View {
    /// Inline titles keep the popovers compact; the Mac has no title display modes.
    @ViewBuilder
    func navigationBarTitleDisplayModeInline() -> some View {
        #if os(iOS)
        navigationBarTitleDisplayMode(.inline)
        #else
        self
        #endif
    }
}
