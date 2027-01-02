import DMInput
import DMLocalization
import DMSettingsPictures
import SwiftUI

/// The keyboard of `KeyboardDiagram` drawn with a `Canvas`: the keys that tell the layout apart are in the accent colour.
/// Mac and iPad draw the same table, so the picture is the same on both.
struct KeyboardDiagramView: View {
    let diagram: KeyboardDiagram
    /// Draws the keys' labels (large figures); thumbnails leave them out.
    var showsLabels = false
    var highlightsDistinguishingKeys = true

    init(_ layout: KeyboardDiagram.Layout, showsLabels: Bool = false, highlightsDistinguishingKeys: Bool = true) {
        diagram = KeyboardDiagram(layout)
        self.showsLabels = showsLabels
        self.highlightsDistinguishingKeys = highlightsDistinguishingKeys
    }

    var body: some View {
        let highlighted = highlightsDistinguishingKeys ? diagram.distinguishing : []
        Canvas { context, size in
            let unit = size.width / KeyboardDiagram.unitsWide
            let gap = unit * 0.07
            for key in diagram.keys {
                let isHighlighted = highlighted.contains(key)
                var path = Path()
                for rect in key.rects {
                    path.addRoundedRect(in: CGRect(x: rect.x * unit + gap, y: rect.y * unit + gap,
                                                   width: rect.width * unit - gap * 2, height: rect.height * unit - gap * 2),
                                        cornerSize: CGSize(width: unit * 0.16, height: unit * 0.16))
                }
                context.fill(path, with: .color(isHighlighted ? Color.accentColor : Color.primary.opacity(0.14)))
                context.stroke(path, with: .color(isHighlighted ? Color.accentColor : Color.primary.opacity(0.32)), lineWidth: 0.6)
                if showsLabels, !key.label.isEmpty, let first = key.rects.first {
                    let text = Text(verbatim: key.label).font(.system(size: unit * 0.42, weight: .medium))
                        .foregroundColor(isHighlighted ? .white : .primary.opacity(0.8))
                    // The label sits in the first rectangle (the top of the L-shaped Return).
                    context.draw(text, at: CGPoint(x: (first.x + first.width / 2) * unit, y: (first.y + first.height / 2) * unit))
                }
            }
        }
        .aspectRatio(KeyboardDiagram.unitsWide / Double(KeyboardDiagram.rowCount), contentMode: .fit)
        .accessibilityHidden(true)
    }
}

/// A thumbnail that cuts the picture in two, like the "Auto" of the Appearance setting: the left half of one layout and the right
/// half of another.
private struct HalfRect: Shape {
    let isLeading: Bool

    func path(in rect: CGRect) -> Path {
        Path(CGRect(x: isLeading ? rect.minX : rect.midX, y: rect.minY, width: rect.width / 2, height: rect.height))
    }
}

/// "Keyboard Layout" as thumbnails with the names below, the way System Settings offers the appearance: the selected one has a
/// frame and a bold name. Replaces the pop-up menu of the same four choices (`KeyboardLayout`).
struct KeyboardLayoutPicker: View {
    @Binding var selection: KeyboardLayout

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            ForEach(KeyboardLayout.allCases, id: \.self) { layout in
                option(layout)
            }
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("KeyboardLayoutPicker")
    }

    private func option(_ layout: KeyboardLayout) -> some View {
        ThumbnailChoiceCard(title: layout.displayName, isSelected: selection == layout,
                            identifier: "KeyboardLayout-\(layout.rawValue)", action: { selection = layout }) {
            thumbnail(layout)
        }
    }

    @ViewBuilder
    private func thumbnail(_ layout: KeyboardLayout) -> some View {
        if let drawn = KeyboardDiagram.Layout(layout) {
            KeyboardDiagramView(drawn)
        } else {
            // Automatic: the layout of the keyboard that is attached, shown as two layouts cut in half.
            ZStack {
                KeyboardDiagramView(.ansi, highlightsDistinguishingKeys: false).mask(HalfRect(isLeading: true))
                KeyboardDiagramView(.jis, highlightsDistinguishingKeys: false).mask(HalfRect(isLeading: false))
            }
        }
    }
}

extension KeyboardLayout {
    /// What the settings call the layout (also under its thumbnail).
    public var displayName: String {
        switch self {
        case .automatic: L10n.text("Automatic")
        case .jis: L10n.text("JIS (Japanese)")
        case .ansi: L10n.text("ANSI (US)")
        case .iso: L10n.text("ISO (International)")
        }
    }
}

/// A key cap drawn the way the clients' own keys are: a rounded rectangle with the key's name. `width` nil makes it as wide as
/// its name needs (at least a key's width).
struct KeyCapView: View {
    let title: String
    var width: CGFloat? = 40
    var isHighlighted = false
    var fontSize: CGFloat = 14
    /// A small cap for a list row (a preset's keys).
    var isCompact = false

    var body: some View {
        let text = Text(verbatim: title)
            .font(.system(size: isCompact ? 11 : fontSize, weight: .semibold))
            .lineLimit(1)
            .foregroundStyle(isHighlighted ? Color.white : Color.primary)
        let radius: CGFloat = isCompact ? 5 : 7
        Group {
            if let width {
                text.minimumScaleFactor(0.6).frame(width: width, height: 34)
            } else if isCompact {
                text.padding(.horizontal, 5).frame(minWidth: 22, minHeight: 22)
            } else {
                text.padding(.horizontal, 8).frame(minWidth: 34, minHeight: 34)
            }
        }
        .background(isHighlighted ? Color.accentColor : Color.primary.opacity(0.12), in: RoundedRectangle(cornerRadius: radius))
        .overlay { RoundedRectangle(cornerRadius: radius).strokeBorder(Color.primary.opacity(0.3), lineWidth: 0.7) }
    }
}

/// A key and the modifiers held with it as key caps in a row (⌃⌥⇧⌘, then the key): how the key mapping screen shows what a
/// rule sends.
struct ChordCapsView: View {
    let chord: KeyChord

    var body: some View {
        HStack(spacing: 4) {
            ForEach(Self.modifierSymbols(of: chord), id: \.self) { symbol in
                KeyCapView(title: symbol, width: nil)
            }
            KeyCapView(title: KeyRemap.keyName(chord.keyCode), width: nil, isHighlighted: true)
        }
    }

    /// The modifier symbols of a chord in the Mac's order (⌃⌥⇧⌘).
    static func modifierSymbols(of chord: KeyChord) -> [String] {
        [("⌃", ModifierKey.controlMask), ("⌥", ModifierKey.optionMask), ("⇧", ModifierKey.shiftMask), ("⌘", ModifierKey.commandMask)]
            .filter { chord.modifiers & $0.1 != 0 }.map(\.0)
    }
}

/// The picture of "Identify Keyboard": the Shift key and the key beside it that is asked for, with an arrow on it (the key
/// the user should press is the one with the arrow), and the layout that was found once the keys are known.
struct KeyboardIdentificationFigure: View {
    let step: KeyboardIdentification.Step

    var body: some View {
        Group {
            switch step {
            case .rightOfLeftShift:
                HStack(alignment: .bottom, spacing: 8) {
                    shift
                    askedKey
                }
            case .leftOfRightShift:
                HStack(alignment: .bottom, spacing: 8) {
                    askedKey
                    shift
                }
            case .finished(let keyboardType):
                if let record = KeyboardIdentificationRecord(keyboardType: keyboardType), let layout = KeyboardDiagram.Layout(record) {
                    KeyboardDiagramView(layout, showsLabels: true).frame(maxWidth: 360)
                }
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 8)
        .accessibilityHidden(true)
        .accessibilityIdentifier("KeyboardIdentificationFigure")
    }

    private var shift: some View {
        Image(systemName: "shift")
            .font(.system(size: 16, weight: .semibold))
            .frame(width: 120, height: 44)
            .background(Color.primary.opacity(0.12), in: RoundedRectangle(cornerRadius: 8))
            .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(Color.primary.opacity(0.3), lineWidth: 0.7) }
    }

    private var askedKey: some View {
        VStack(spacing: 2) {
            Image(systemName: "arrow.down")
                .font(.system(size: 26, weight: .bold))
                .foregroundStyle(Color.accentColor)
            Text(verbatim: "?")
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 44, height: 44)
                .background(Color.accentColor, in: RoundedRectangle(cornerRadius: 8))
        }
    }
}

/// "Right ⌘ Is the Windows Key": the two ⌘ keys of a Mac keyboard and what each sends to a Windows server whose ⌘ is Ctrl.
struct CommandKeysFigure: View {
    let isRightCommandWindowsKey: Bool

    var body: some View {
        // The space bar between the keys says which is the left one and which the right one.
        HStack(alignment: .top, spacing: 8) {
            column(command: "⌘", sends: "Ctrl", highlighted: false)
            RoundedRectangle(cornerRadius: 7)
                .fill(Color.primary.opacity(0.08))
                .overlay { RoundedRectangle(cornerRadius: 7).strokeBorder(Color.primary.opacity(0.2), lineWidth: 0.7) }
                .frame(width: 130, height: 34)
            column(command: "⌘", sends: isRightCommandWindowsKey ? "⊞" : "Ctrl", highlighted: isRightCommandWindowsKey)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 4)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(isRightCommandWindowsKey
            ? L10n.text("The left ⌘ is Ctrl and the right ⌘ is the Windows key.")
            : L10n.text("Both ⌘ keys are Ctrl."))
        .accessibilityIdentifier("CommandKeysFigure")
    }

    private func column(command: String, sends: String, highlighted: Bool) -> some View {
        VStack(spacing: 4) {
            KeyCapView(title: command, width: 52)
            Image(systemName: "arrow.down")
                .font(.system(size: 14, weight: .bold))
                .foregroundStyle(.secondary)
            KeyCapView(title: sends, width: 52, isHighlighted: highlighted, fontSize: sends == "⊞" ? 20 : 14)
        }
    }
}
