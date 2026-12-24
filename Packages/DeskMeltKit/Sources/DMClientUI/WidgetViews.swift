import DMClient
import DMLocalization
import DMProtocol
import DMTheme
import SwiftUI

/// The chosen desktop widgets of a server over a dimmed background (G-102): over the stage on the iPad and iPhone, in a
/// panel on the Mac. They are pictures only; a tap anywhere closes them. Pictures are asked for while this is on screen.
public struct WidgetOverlayContent: View {
    let connection: HostConnection
    let close: () -> Void
    let choose: () -> Void
    @Environment(\.scenePhase) private var scenePhase
    @State private var showing = WidgetShowing()

    public init(connection: HostConnection, close: @escaping () -> Void, choose: @escaping () -> Void) {
        self.connection = connection
        self.close = close
        self.choose = choose
    }

    public var body: some View {
        GeometryReader { geometry in
            content(in: geometry.size)
                .frame(width: geometry.size.width, height: geometry.size.height)
        }
        .background(Color.black.opacity(0.55).ignoresSafeArea())
        .contentShape(Rectangle())
        .onTapGesture(perform: close)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("WidgetOverlay")
        .onAppear { showing.show(connection, forPicker: false) }
        .onDisappear { showing.hide(connection) }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { showing.show(connection, forPicker: false) } else { showing.hide(connection) }
        }
    }

    @ViewBuilder
    private func content(in size: CGSize) -> some View {
        let widgets = connection.chosenWidgets
        if connection.widgetList == nil {
            ProgressView(L10n.text("Loading Widgets…"))
                .padding(24)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16))
        } else if widgets.isEmpty {
            VStack(spacing: 12) {
                Text(L10n.text("None of the chosen widgets is on the server now."))
                    .multilineTextAlignment(.center)
                Button(L10n.text("Choose Widgets…"), action: choose)
                    .buttonStyle(.brand)
            }
            .padding(24)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16))
            .padding(24)
        } else {
            let layout = WidgetOverlayLayout.make(sizes: widgets.map(\.size), in: size)
            ScrollView(.vertical) {
                ZStack(alignment: .topLeading) {
                    ForEach(Array(widgets.enumerated()), id: \.element.windowID) { index, widget in
                        let frame = layout.frames[index]
                        WidgetTile(widget: widget, picture: connection.widgetPictures[widget.windowID],
                                   cornerRadius: layout.cornerRadius)
                            .frame(width: frame.width, height: frame.height)
                            .offset(x: frame.minX, y: frame.minY)
                    }
                }
                .frame(width: layout.contentSize.width, height: layout.contentSize.height, alignment: .topLeading)
            }
            .scrollDisabled(layout.contentSize.height <= size.height)
            .scrollIndicators(.hidden)
        }
    }
}

/// The show a view of widgets holds on its connection: hiding ends only that one, so a view that leaves after another
/// came (a sheet dismissed after the overlay appeared) does not stop the newer one.
@MainActor private final class WidgetShowing {
    private var token: UInt64?

    func show(_ connection: HostConnection, forPicker: Bool) {
        token = connection.showWidgets(forPicker: forPicker)
    }

    func hide(_ connection: HostConnection) {
        guard let token else { return }
        self.token = nil
        connection.hideWidgets(token: token)
    }
}

/// One widget's latest picture with the widget's rounded corners, or a placeholder until it comes.
struct WidgetTile: View {
    let widget: WidgetInfo
    let picture: WidgetPictureImage?
    let cornerRadius: Double

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        Group {
            if let picture {
                Image(decorative: picture.image, scale: 1)
                    .resizable()
                    .interpolation(.high)
            } else {
                shape.fill(.regularMaterial)
                    .overlay { ProgressView() }
            }
        }
        .clipShape(shape)
        .accessibilityElement()
        .accessibilityLabel(widget.title)
        .accessibilityAddTraits(.isImage)
    }
}

/// Chooses which of a server's widgets to show and in which order (G-102): the chosen ones first, in their order, then the
/// others. A tap adds or removes a widget; the chosen ones are dragged into order.
public struct WidgetPickerView: View {
    let connection: HostConnection
    let done: () -> Void
    @Environment(\.scenePhase) private var scenePhase
    @State private var showing = WidgetShowing()

    public init(connection: HostConnection, done: @escaping () -> Void) {
        self.connection = connection
        self.done = done
    }

    public var body: some View {
        NavigationStack {
            list
                .navigationTitle(L10n.text("Widgets"))
                #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
                #endif
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button(L10n.text("Done"), action: done)
                    }
                }
        }
        #if os(macOS)
        .frame(minWidth: 420, minHeight: 480)
        #endif
        .onAppear { showing.show(connection, forPicker: true) }
        .onDisappear { showing.hide(connection) }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { showing.show(connection, forPicker: true) } else { showing.hide(connection) }
        }
    }

    @ViewBuilder
    private var list: some View {
        let all = connection.widgetList?.widgets
        let chosen = connection.chosenWidgets
        let chosenKeys = Set(chosen.map(\.key))
        let missing = connection.chosenWidgetKeys.filter { key in !(all ?? []).contains { $0.key == key } }
        List {
            Section {
                if chosen.isEmpty {
                    Text(L10n.text("Choose widgets from the list below."))
                        .foregroundStyle(.secondary)
                }
                ForEach(chosen) { widget in
                    row(widget, isChosen: true)
                }
                .onMove { from, to in
                    var keys = chosen.map(\.key)
                    keys.move(fromOffsets: from, toOffset: to)
                    connection.setChosenWidgetKeys(keys + missing)
                }
            } header: {
                Text(L10n.text("Chosen Widgets"))
            } footer: {
                if all != nil, !missing.isEmpty {
                    HStack(alignment: .firstTextBaseline) {
                        Text(L10n.text("Some chosen widgets are not on the server now."))
                        Button(L10n.text("Forget Them")) {
                            connection.setChosenWidgetKeys(chosen.map(\.key))
                        }
                    }
                }
            }
            Section(L10n.text("Other Widgets")) {
                if all == nil {
                    ProgressView(L10n.text("Loading Widgets…"))
                } else if all?.isEmpty == true {
                    Text(L10n.text("The server has no widgets on its desktop."))
                        .foregroundStyle(.secondary)
                }
                ForEach((all ?? []).filter { !chosenKeys.contains($0.key) }) { widget in
                    row(widget, isChosen: false)
                }
            }
        }
    }

    private func row(_ widget: WidgetInfo, isChosen: Bool) -> some View {
        Button {
            connection.setChosenWidgetKeys(WidgetSelection.toggled(connection.chosenWidgetKeys, key: widget.key))
        } label: {
            HStack(spacing: 12) {
                let side = 44.0
                let scale = side / max(1, max(widget.size.width, widget.size.height))
                WidgetTile(widget: widget, picture: connection.widgetPictures[widget.windowID],
                           cornerRadius: WidgetOverlayLayout.cornerRadius * scale)
                    .frame(width: widget.size.width * scale, height: widget.size.height * scale)
                    .frame(width: side, height: side)
                VStack(alignment: .leading, spacing: 2) {
                    Text(widget.title).foregroundStyle(.primary)
                    Text(widget.appName).font(.caption).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
                Image(systemName: isChosen ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(isChosen ? AnyShapeStyle(DeskMeltTheme.brand) : AnyShapeStyle(.secondary))
                    .imageScale(.large)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isChosen ? .isSelected : [])
    }
}
