import DMClient
import DMClientUI
import DMInput
import DMLocalization
import SwiftUI

/// The key palette floating over the window, for apps whose bar floats (`KeyPaletteController.isFloating`): the same preset
/// and modifiers as on the text bar, without the software keyboard, and without moving the video or resizing the window
/// (it plays no part in `WindowStage.textBarTop`). Moved with its grip, kept wholly on screen and above the text bar
/// (`FloatingKeyPalettePlacement`), where it was left (`ClientSettings.floatingKeyPalettePosition`), and folded into one round
/// button when not wanted. It covers the stage's canvas area and takes touches only where it is drawn.
struct FloatingKeyPalette: View {
    let stage: WindowStage
    let settings: ClientSettings
    let appSettings: () -> Void
    let editPresets: () -> Void

    @State private var size: CGSize = .zero
    /// The bar's position (fractions of the area) while it is dragged, and its center when the drag began.
    @State private var dragPosition: CGPoint?
    @State private var dragStart: CGPoint?

    private static let coordinateSpace = "FloatingKeyPaletteArea"

    var body: some View {
        GeometryReader { geometry in
            let area = geometry.size
            // The text bar and the software keyboard cover the area from the bottom (global coordinates).
            let visibleHeight = min(area.height, (stage.textBarTop ?? .infinity) - geometry.frame(in: .global).minY)
            let center = FloatingKeyPalettePlacement.center(for: dragPosition ?? settings.floatingKeyPalettePosition, size: size,
                                                        in: area, visibleHeight: visibleHeight)
            let drag = moveGesture(center: center, area: area, visibleHeight: visibleHeight)
            Group {
                if settings.isFloatingKeyPaletteCollapsed {
                    collapsed(drag: drag)
                } else {
                    expanded(drag: drag)
                        .modifier(WidthLimit(maxWidth: max(area.width - 2 * FloatingKeyPalettePlacement.margin, 0)))
                }
            }
            .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0 }
            .position(center)
        }
        .coordinateSpace(.named(Self.coordinateSpace))
        .animation(.snappy(duration: 0.2), value: settings.isFloatingKeyPaletteCollapsed)
    }

    private var keyPalette: KeyPaletteController { stage.keyPalette }

    private func expanded(drag: some Gesture) -> some View {
        HStack(spacing: 6) {
            // A grabber, as on a sheet, turned upright.
            Capsule()
                .fill(Color.secondary)
                .frame(width: 5, height: 22)
                .frame(width: 22, height: 36)
                .contentShape(Rectangle())
                .gesture(drag)
                .accessibilityLabel(L10n.text("Move Key Palette"))
                .accessibilityIdentifier("MoveKeyPalette")
            KeyPalettePresetMenu(keyPalette: keyPalette, setFloating: { stage.setKeyPaletteFloating($0) }, appSettings: appSettings, editPresets: editPresets)
            // The keys at their own width while they fit, else a row that scrolls.
            ViewThatFits(in: .horizontal) {
                KeyPaletteKeys(keyPalette: keyPalette)
                ScrollView(.horizontal) {
                    KeyPaletteKeys(keyPalette: keyPalette)
                }
                .scrollIndicators(.hidden)
                .scrollDismissesKeyboard(.never)
                .frame(height: 38)
            }
            Button {
                settings.isFloatingKeyPaletteCollapsed = true
            } label: {
                Image(systemName: "chevron.down.circle.fill")
                    .font(.system(size: 20))
                    .symbolRenderingMode(.hierarchical)
                    .frame(width: 32, height: 36)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L10n.text("Fold Key Palette"))
            .accessibilityIdentifier("FoldKeyPalette")
        }
        .padding(6)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .shadow(color: .black.opacity(0.3), radius: 10, y: 4)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("FloatingKeyPalette")
    }

    /// One round button; a tap unfolds the bar, a drag moves it. Filled while a modifier applies, so that a held ⌃
    /// is not forgotten.
    private func collapsed(drag: some Gesture) -> some View {
        let isModifierOn = keyPalette.latch.activeFlags != 0
        return Image(systemName: "keyboard")
            .font(.system(size: 18, weight: .semibold))
            .foregroundStyle(isModifierOn ? Color.white : Color.primary)
            .frame(width: 48, height: 48)
            .background(isModifierOn ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.regularMaterial), in: Circle())
            .shadow(color: .black.opacity(0.3), radius: 8, y: 3)
            .contentShape(Circle())
            .onTapGesture { settings.isFloatingKeyPaletteCollapsed = false }
            .gesture(drag)
            .accessibilityElement()
            .accessibilityAddTraits(.isButton)
            .accessibilityLabel(L10n.text("Show Key Palette"))
            .accessibilityIdentifier("UnfoldKeyPalette")
            .accessibilityAction { settings.isFloatingKeyPaletteCollapsed = false }
    }

    /// Moves the bar with the finger, kept inside the visible area; where it is dropped is remembered.
    private func moveGesture(center: CGPoint, area: CGSize, visibleHeight: CGFloat) -> some Gesture {
        DragGesture(minimumDistance: 2, coordinateSpace: .named(Self.coordinateSpace))
            .onChanged { value in
                let start = dragStart ?? center
                dragStart = start
                let moved = CGPoint(x: start.x + value.translation.width, y: start.y + value.translation.height)
                let kept = FloatingKeyPalettePlacement.center(for: FloatingKeyPalettePlacement.position(for: moved, in: area),
                                                          size: size, in: area, visibleHeight: visibleHeight)
                dragPosition = FloatingKeyPalettePlacement.position(for: kept, in: area)
            }
            .onEnded { _ in
                if let dragPosition { settings.floatingKeyPalettePosition = dragPosition }
                dragPosition = nil
                dragStart = nil
            }
    }
}

/// Offers its content at most `maxWidth` and takes the content's own size, so that a bar narrower than the limit is
/// not widened (as `frame(maxWidth:)` would) and a wider one scrolls its keys.
private struct WidthLimit: ViewModifier {
    let maxWidth: CGFloat

    func body(content: Content) -> some View {
        WidthLimitLayout(maxWidth: maxWidth) { content }
    }
}

private struct WidthLimitLayout: Layout {
    let maxWidth: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = min(proposal.width ?? maxWidth, maxWidth)
        return subviews.first?.sizeThatFits(ProposedViewSize(width: width, height: proposal.height)) ?? .zero
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: CGPoint(x: bounds.midX, y: bounds.midY), anchor: .center,
                              proposal: ProposedViewSize(width: bounds.width, height: bounds.height))
    }
}
