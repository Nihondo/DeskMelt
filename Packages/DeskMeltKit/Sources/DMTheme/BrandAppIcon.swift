import ImageIO
import SwiftUI

/// DeskMelt's app icon (`images/deskmelt.icon`: the artwork at 75 % on white, in an app icon's rounded square) for
/// platforms that cannot ask the system for it. The Mac asks `NSApp.applicationIconImage` instead, which is the real thing.
///
/// The picture is a plain PNG of this package's resource bundle, read with ImageIO: `Image(_:bundle:)` looks names up
/// in asset catalogs, and showed nothing on an iPhone and an iPad (2026-11-21).
public struct BrandAppIcon: View {
    let size: CGFloat

    public init(size: CGFloat) {
        self.size = size
    }

    public var body: some View {
        Group {
            if let picture = Self.picture {
                Image(decorative: picture, scale: 1)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
            } else {
                Color.white
            }
        }
        .frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: size * 0.2237))
        .overlay {
            RoundedRectangle(cornerRadius: size * 0.2237).strokeBorder(DeskMeltTheme.cardBorder)
        }
        .accessibilityHidden(true)
    }

    /// The icon's picture, read once; nil if the resource cannot be read.
    static let picture: CGImage? = {
        guard let url = Bundle.module.url(forResource: "BrandAppIcon", withExtension: "png"),
              let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        return CGImageSourceCreateImageAtIndex(source, 0, nil)
    }()
}
