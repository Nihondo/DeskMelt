import SwiftUI

/// nihondo's look on top of the platform's own: the cool-blue gradient `#7799dd → #5674b9` marks primary actions and
/// selection, rounded cards hold content, and everything else stays native (sidebars, materials, Liquid Glass on
/// macOS 26 / iOS 26). The gradient keeps its colors in dark mode.
public enum DeskMeltTheme {
    public static let gradientStart = Color(red: 0x77 / 255, green: 0x99 / 255, blue: 0xDD / 255)
    public static let gradientEnd = Color(red: 0x56 / 255, green: 0x74 / 255, blue: 0xB9 / 255)
    public static let brandGradient = LinearGradient(colors: [gradientStart, gradientEnd],
                                                     startPoint: .topLeading, endPoint: .bottomTrailing)
    /// Solid brand blue for icons and text off the gradient; lighter in dark mode for contrast.
    public static let brand = Color(light: Color(red: 0x56 / 255, green: 0x74 / 255, blue: 0xB9 / 255),
                                    dark: Color(red: 0x6A / 255, green: 0x8E / 255, blue: 0xCF / 255))
    /// Subtle brand fill for selected and highlighted rows.
    public static let brandLight = Color(light: Color(red: 0xEE / 255, green: 0xF2 / 255, blue: 0xFA / 255),
                                         dark: Color(red: 0x56 / 255, green: 0x74 / 255, blue: 0xB9 / 255).opacity(0.22))
    /// The six server colors as red, green and blue (0...1) for the light and the dark appearance, ordered to match
    /// DMClient's `ServerColor` indices; the first is `brand`. The Windows client has the same table
    /// (`dm-client-core/src/server_color.rs`); both pass `Tests/Fixtures/client/server-color.json`.
    // parity: P-server-color
    public static let serverColorComponents: [(light: [Double], dark: [Double])] = [
        ([0x56 / 255, 0x74 / 255, 0xB9 / 255], [0x6A / 255, 0x8E / 255, 0xCF / 255]),
        ([0.12, 0.52, 0.38], [0.35, 0.78, 0.58]),
        ([0.65, 0.35, 0.08], [0.96, 0.68, 0.32]),
        ([0.52, 0.32, 0.72], [0.74, 0.58, 0.94]),
        ([0.72, 0.27, 0.38], [0.96, 0.53, 0.63]),
        ([0.06, 0.48, 0.60], [0.29, 0.75, 0.88]),
    ]
    /// Six server colors, ordered to match DMClient's `ServerColor` indices.
    public static let serverColors: [Color] = serverColorComponents.map { light, dark in
        Color(light: Color(red: light[0], green: light[1], blue: light[2]), dark: Color(red: dark[0], green: dark[1], blue: dark[2]))
    }
    public static let cardBorder = Color(light: Color(red: 0xEB / 255, green: 0xEC / 255, blue: 0xF0 / 255),
                                         dark: Color.white.opacity(0.10))
    public static let shadow = Color(red: 23 / 255, green: 43 / 255, blue: 77 / 255)

    public static let success = Color(red: 0x36 / 255, green: 0xB3 / 255, blue: 0x7E / 255)
    public static let warning = Color(light: Color(red: 0xE5 / 255, green: 0x8E / 255, blue: 0x00 / 255),
                                      dark: Color(red: 0xFF / 255, green: 0xB0 / 255, blue: 0x20 / 255))
    public static let danger = Color(red: 0xDE / 255, green: 0x35 / 255, blue: 0x0B / 255)

    public enum Radius {
        public static let small: CGFloat = 4
        public static let medium: CGFloat = 8
        public static let large: CGFloat = 12
        public static let card: CGFloat = 16
    }

    /// 150–250 ms, no bounce.
    public static let animation = Animation.easeOut(duration: 0.2)
}

extension Color {
    /// A color that follows the light or dark appearance.
    public init(light: Color, dark: Color) {
        #if canImport(AppKit) && !targetEnvironment(macCatalyst)
        self.init(nsColor: NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.darkAqua, .vibrantDark]) != nil ? NSColor(dark) : NSColor(light)
        })
        #elseif canImport(UIKit)
        self.init(uiColor: UIColor { traits in traits.userInterfaceStyle == .dark ? UIColor(dark) : UIColor(light) })
        #else
        self = light
        #endif
    }
}

/// The primary action: white text on the brand gradient.
public struct BrandButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.controlSize) private var controlSize

    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        let isSmall = controlSize == .small || controlSize == .mini
        let isPressed = configuration.isPressed
        let opacity: Double = isEnabled ? (isPressed ? 0.88 : 1) : 0.45
        return configuration.label
            .font(isSmall ? Font.callout.weight(.semibold) : Font.body.weight(.semibold))
            .foregroundStyle(Color.white)
            .padding(.horizontal, isSmall ? 10 : 14)
            .padding(.vertical, isSmall ? 4 : 7)
            .background(DeskMeltTheme.brandGradient, in: RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.medium))
            .shadow(color: DeskMeltTheme.gradientEnd.opacity(isPressed ? 0.15 : 0.3), radius: 6, y: 2)
            .opacity(opacity)
            .animation(DeskMeltTheme.animation, value: isPressed)
    }
}

extension ButtonStyle where Self == BrandButtonStyle {
    public static var brand: BrandButtonStyle { BrandButtonStyle() }
}

extension View {
    /// A rounded card: 16 pt corners, a hairline border and a soft cool shadow. `accent` draws the 3 pt top border.
    public func cardStyle(accent: Color? = nil, padding: CGFloat = 16) -> some View {
        self.padding(padding)
            .background(.background, in: RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.card))
            .overlay(alignment: .top) {
                if let accent {
                    UnevenRoundedRectangle(topLeadingRadius: DeskMeltTheme.Radius.card, topTrailingRadius: DeskMeltTheme.Radius.card)
                        .fill(accent)
                        .frame(height: 3)
                }
            }
            .overlay(RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.card).strokeBorder(DeskMeltTheme.cardBorder))
            .shadow(color: DeskMeltTheme.shadow.opacity(0.08), radius: 4, y: 2)
    }

    /// Liquid Glass where the system has it (macOS 26 / iOS 26), a material otherwise.
    @ViewBuilder
    public func glassBackground(cornerRadius: CGFloat = DeskMeltTheme.Radius.large) -> some View {
        if #available(macOS 26, iOS 26, *) {
            self.glassEffect(.regular, in: RoundedRectangle(cornerRadius: cornerRadius))
        } else {
            self.background(.regularMaterial, in: RoundedRectangle(cornerRadius: cornerRadius))
        }
    }
}

/// A small status dot.
public struct StatusDot: View {
    let color: Color

    public init(_ color: Color) {
        self.color = color
    }

    public var body: some View {
        Circle().fill(color).frame(width: 8, height: 8)
            .overlay(Circle().strokeBorder(.black.opacity(0.08)))
    }
}
