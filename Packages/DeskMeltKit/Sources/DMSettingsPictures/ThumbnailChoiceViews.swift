import DMInput
import SwiftUI

/// A choice as a card with a picture and its name below, like the Appearance setting of System Settings: the selected card has a
/// frame and a bold name. `KeyboardLayoutPicker` and `ThumbnailChoicePicker` are made of these.
public struct ThumbnailChoiceCard<Picture: View>: View {
    let title: String
    let isSelected: Bool
    let identifier: String
    let action: () -> Void
    let picture: () -> Picture

    public init(title: String, isSelected: Bool, identifier: String, action: @escaping () -> Void, @ViewBuilder picture: @escaping () -> Picture) {
        self.title = title
        self.isSelected = isSelected
        self.identifier = identifier
        self.action = action
        self.picture = picture
    }

    public var body: some View {
        Button(action: action) {
            VStack(spacing: 6) {
                picture()
                    .padding(6)
                    .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 8))
                    .overlay {
                        RoundedRectangle(cornerRadius: 8)
                            .strokeBorder(isSelected ? Color.accentColor : Color.primary.opacity(0.15), lineWidth: isSelected ? 3 : 1)
                    }
                Text(title)
                    .font(.caption)
                    .fontWeight(isSelected ? .bold : .regular)
                    .foregroundStyle(isSelected ? Color.primary : Color.secondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .buttonStyle(.plain)
        .frame(maxWidth: .infinity)
        .accessibilityLabel(title)
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
        .accessibilityIdentifier(identifier)
    }
}

/// A `SettingsThumbnail` drawn with a `Canvas`.
public struct SettingsThumbnailView: View {
    let thumbnail: SettingsThumbnail

    public init(thumbnail: SettingsThumbnail) {
        self.thumbnail = thumbnail
    }

    public var body: some View {
        ThumbnailShapesView(shapes: thumbnail.shapes)
    }

    public static func color(_ role: SettingsThumbnail.Role, isDark: Bool) -> Color {
        ThumbnailShapesView.color(role, isDark: isDark)
    }
}

/// A small game controller with one control lit (`GamepadLocator`): the row of a game controller profile says where the control is.
public struct GamepadLocatorView: View {
    let control: GamepadControl

    public init(control: GamepadControl) {
        self.control = control
    }

    public var body: some View {
        ThumbnailShapesView(shapes: GamepadLocator.shapes(highlighting: control))
    }
}

/// A game controller to tap: the control nearest to the touch is picked (`GamepadLocator.control(atX:y:)`, which lets a finger hit
/// the small stick directions), and `onPick` is told which. The control last picked stays lit.
public struct GamepadPickerView: View {
    let lit: GamepadControl?
    let onPick: (GamepadControl) -> Void

    public init(lit: GamepadControl? = nil, onPick: @escaping (GamepadControl) -> Void) {
        self.lit = lit
        self.onPick = onPick
    }

    public var body: some View {
        GeometryReader { geometry in
            let scale = geometry.size.width / SettingsThumbnail.width
            ThumbnailShapesView(shapes: GamepadLocator.shapes(highlighting: lit))
                .frame(width: geometry.size.width, height: geometry.size.width * SettingsThumbnail.height / SettingsThumbnail.width)
                .contentShape(Rectangle())
                .gesture(SpatialTapGesture().onEnded { tap in
                    if let control = GamepadLocator.control(atX: tap.location.x / scale, y: tap.location.y / scale) { onPick(control) }
                })
        }
        .aspectRatio(SettingsThumbnail.width / SettingsThumbnail.height, contentMode: .fit)
        .accessibilityHidden(true)
        .accessibilityIdentifier("GamepadPicker")
    }
}

/// Shapes on the 160 × 100 grid of `SettingsThumbnail`, drawn with a `Canvas` in the colours of their roles.
public struct ThumbnailShapesView: View {
    let shapes: [SettingsThumbnail.Shape]
    @Environment(\.colorScheme) private var colorScheme

    public init(shapes: [SettingsThumbnail.Shape]) {
        self.shapes = shapes
    }

    public var body: some View {
        let isDark = colorScheme == .dark
        Canvas { context, size in
            let scale = size.width / SettingsThumbnail.width
            for shape in shapes {
                let rect = CGRect(x: shape.x * scale, y: shape.y * scale, width: shape.width * scale, height: shape.height * scale)
                let path: Path = switch shape.kind {
                case .rect: Path(roundedRect: rect, cornerRadius: shape.cornerRadius * scale)
                case .ellipse: Path(ellipseIn: rect)
                }
                if let fill = shape.fill { context.fill(path, with: .color(Self.color(fill, isDark: isDark))) }
                if let stroke = shape.stroke {
                    context.stroke(path, with: .color(Self.color(stroke, isDark: isDark)),
                                   style: StrokeStyle(lineWidth: max(shape.strokeWidth * scale, 0.6), dash: shape.isDashed ? [3 * scale, 2 * scale] : []))
                }
            }
        }
        .aspectRatio(SettingsThumbnail.width / SettingsThumbnail.height, contentMode: .fit)
        .accessibilityHidden(true)
    }

    static func color(_ role: SettingsThumbnail.Role, isDark: Bool) -> Color {
        guard let c = role.components(isDark: isDark) else { return Color.accentColor }
        return Color(red: c[0], green: c[1], blue: c[2])
    }
}

/// A setting whose choices are pictures: the title above, the cards in a row (or a grid for many) and the same choices as a
/// pop-up menu would offer. Each card's identifier is `<identifierPrefix>-<index>`.
public struct ThumbnailChoicePicker<Value: Hashable>: View {
    public struct Option {
        let value: Value
        let title: String
        let thumbnail: SettingsThumbnail

        public init(value: Value, title: String, thumbnail: SettingsThumbnail) {
            self.value = value
            self.title = title
            self.thumbnail = thumbnail
        }
    }

    let title: String
    let options: [Option]
    @Binding var selection: Value
    var identifierPrefix: String
    var columns = 0

    public init(title: String, options: [Option], selection: Binding<Value>, identifierPrefix: String, columns: Int = 0) {
        self.title = title
        self.options = options
        self._selection = selection
        self.identifierPrefix = identifierPrefix
        self.columns = columns
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title)
            // The cards are laid out in at least three columns, so that two cards are as wide as the cards of a row of three (the
            // free column stays empty) instead of filling the whole row.
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 12, alignment: .top),
                                     count: columns > 0 ? columns : max(3, options.count)),
                      alignment: .leading, spacing: 12) {
                ForEach(Array(options.enumerated()), id: \.offset) { index, option in
                    ThumbnailChoiceCard(title: option.title, isSelected: selection == option.value,
                                        identifier: "\(identifierPrefix)-\(index)", action: { selection = option.value }) {
                        SettingsThumbnailView(thumbnail: option.thumbnail)
                    }
                }
            }
        }
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
    }
}

/// What each choice of a setting means, as pictures with their names and nothing to pick: for a setting that appears in several
/// rows with the same choices (the shortcuts), so that the pictures are shown once above them.
public struct ThumbnailLegend: View {
    public struct Entry {
        let title: String
        let thumbnail: SettingsThumbnail

        public init(title: String, thumbnail: SettingsThumbnail) {
            self.title = title
            self.thumbnail = thumbnail
        }
    }

    let entries: [Entry]

    public init(entries: [Entry]) {
        self.entries = entries
    }

    public var body: some View {
        HStack(alignment: .top, spacing: 12) {
            ForEach(Array(entries.enumerated()), id: \.offset) { _, entry in
                VStack(spacing: 6) {
                    SettingsThumbnailView(thumbnail: entry.thumbnail)
                        .padding(6)
                        .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 8))
                        .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(Color.primary.opacity(0.15), lineWidth: 1) }
                    Text(entry.title)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .frame(maxWidth: .infinity)
            }
        }
        .padding(.vertical, 4)
        .accessibilityHidden(true)
    }
}

/// The faded-window setting as a picture: an inactive window at the chosen opacity behind the active one.
public struct FadedWindowPreview: View {
    let opacity: Double

    public init(opacity: Double) {
        self.opacity = opacity
    }

    public var body: some View {
        ZStack {
            SettingsThumbnailView(thumbnail: .fadeScreen)
            SettingsThumbnailView(thumbnail: .fadeInactiveWindow).opacity(opacity)
            SettingsThumbnailView(thumbnail: .fadeActiveWindow)
        }
        .accessibilityHidden(true)
    }
}

/// The ring that closes while a finger stays down, animated for the long press time that is chosen (`LongPressRingPreview`).
public struct LongPressRingView: View {
    let duration: Double

    public init(duration: Double) {
        self.duration = duration
    }

    public var body: some View {
        TimelineView(.animation) { context in
            let progress = LongPressRingPreview.progress(elapsed: context.date.timeIntervalSinceReferenceDate, duration: duration)
            ZStack {
                Circle().stroke(Color.primary.opacity(0.18), lineWidth: 3)
                Circle().trim(from: 0, to: progress)
                    .stroke(Color.accentColor, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                    .rotationEffect(.degrees(-90))
            }
        }
        .frame(width: 26, height: 26)
        .accessibilityHidden(true)
    }
}
