import AppKit
import UniformTypeIdentifiers

/// The icon of a Dock proxy: the remote app's icon with a round badge at the bottom right (a white disc with the
/// artwork of DeskMelt's icon, `ProxyBadge.png` copied from `images/deskmelt.icon` at build time), so that remote apps
/// stand apart from local ones.
enum ProxyIconRenderer {
    /// Part of `ProxyBundleBuilder`'s content hash: bump it when the drawing changes so that existing proxies are redrawn.
    static let version = 2
    private static let masterSize = 1024
    private static let icnsSizes = [16, 32, 64, 128, 256, 512, 1024]
    /// Apple's icon grid in a 1024 canvas: the rounded square is 824 wide, 100 from each edge (corner radius about 185).
    private static let gridInset: CGFloat = 100
    /// Icons drawn larger than this (in a 1024 canvas) ignore the grid — Windows icons fill the whole square — and are
    /// scaled down into it, or they look much larger than the other icons in the Dock and ⌘Tab. Mac icons stay as they are.
    private static let maximumArtworkSide: CGFloat = 920

    /// Writes the badged icon as an .icns file. `png` nil uses the generic app icon.
    static func writeICNS(appIconPNG png: Data?, to url: URL) -> Bool {
        let icon = png.flatMap(NSImage.init(data:)) ?? NSWorkspace.shared.icon(for: .applicationBundle)
        guard let master = badged(icon),
              let destination = CGImageDestinationCreateWithURL(url as CFURL, UTType.icns.identifier as CFString,
                                                                icnsSizes.count, nil) else { return false }
        for size in icnsSizes {
            guard let image = scaled(master, to: size) else { return false }
            CGImageDestinationAddImage(destination, image, nil)
        }
        return CGImageDestinationFinalize(destination)
    }

    /// The badged icon as a PNG, for a proxy that is already running (`ProxyMessage.setIcon`).
    static func badgedPNG(appIconPNG png: Data?) -> Data? {
        let icon = png.flatMap(NSImage.init(data:)) ?? NSWorkspace.shared.icon(for: .applicationBundle)
        guard let image = badged(icon).flatMap({ scaled($0, to: 512) }) else { return nil }
        return NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
    }

    private static func badged(_ icon: NSImage) -> CGImage? {
        guard let context = makeContext(size: masterSize) else { return nil }
        let size = CGFloat(masterSize)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        icon.draw(in: iconRect(icon, size: size))

        // Inside the rounded square of the icon grid: macOS 26 puts icons whose drawing goes beyond it in a gray frame.
        // The circle touches neither edge of the grid (the continuous corner already bends where it would touch them).
        let scale = size / 1024
        let radius = 215 * scale, margin = 14 * scale
        let center = CGPoint(x: size - gridInset * scale - margin - radius, y: gridInset * scale + margin + radius)
        let badge = CGRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2)
        // White like DeskMelt's icon, so that its colorful artwork stays clear; a soft shadow and a thin gray edge set
        // it off from white app icons.
        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.35)
        shadow.shadowBlurRadius = 10 * scale
        shadow.shadowOffset = CGSize(width: 0, height: -3 * scale)
        shadow.set()
        NSColor.white.setFill()
        NSBezierPath(ovalIn: badge).fill()
        NSGraphicsContext.restoreGraphicsState()
        let edgeWidth = 5 * scale
        let edge = NSBezierPath(ovalIn: badge.insetBy(dx: edgeWidth / 2, dy: edgeWidth / 2))
        edge.lineWidth = edgeWidth
        NSColor.black.withAlphaComponent(0.12).setStroke()
        edge.stroke()
        if let artwork = badgeArtwork {
            // The artwork is wider than tall and its corners are transparent; the circle clips what is not.
            let aspect = artwork.size.width / max(artwork.size.height, 1)
            let width = badge.width * 0.8, height = width / aspect
            NSGraphicsContext.saveGraphicsState()
            NSBezierPath(ovalIn: badge.insetBy(dx: edgeWidth, dy: edgeWidth)).addClip()
            artwork.draw(in: CGRect(x: badge.midX - width / 2, y: badge.midY - height / 2, width: width, height: height))
            NSGraphicsContext.restoreGraphicsState()
        }
        NSGraphicsContext.restoreGraphicsState()
        return context.makeImage()
    }

    /// Where to draw the app's icon: the whole canvas, unless what it draws is larger than a Mac icon (see
    /// `maximumArtworkSide`); then its opaque part is fitted into the grid's square, centered.
    private static func iconRect(_ icon: NSImage, size: CGFloat) -> CGRect {
        let full = CGRect(x: 0, y: 0, width: size, height: size)
        let scale = size / 1024
        guard let opaque = opaqueBounds(icon, size: Int(size)),
              max(opaque.width, opaque.height) > maximumArtworkSide * scale else { return full }
        let grid = full.insetBy(dx: gridInset * scale, dy: gridInset * scale)
        let factor = grid.width / max(opaque.width, opaque.height)
        // Moves the opaque part's center onto the grid's center.
        return CGRect(x: grid.midX - opaque.midX * factor, y: grid.midY - opaque.midY * factor,
                      width: size * factor, height: size * factor)
    }

    /// The part of the icon drawn at `size` whose alpha is above half, in bottom-left-origin pixels.
    private static func opaqueBounds(_ icon: NSImage, size: Int) -> CGRect? {
        guard let context = makeContext(size: size), let data = context.data else { return nil }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        icon.draw(in: CGRect(x: 0, y: 0, width: size, height: size))
        NSGraphicsContext.restoreGraphicsState()
        let pixels = data.bindMemory(to: UInt8.self, capacity: context.bytesPerRow * size)
        var minX = size, maxX = -1, minRow = size, maxRow = -1
        for row in 0..<size {
            let line = pixels + row * context.bytesPerRow
            for x in 0..<size where line[x * 4 + 3] > 128 {
                minX = min(minX, x); maxX = max(maxX, x)
                minRow = min(minRow, row); maxRow = max(maxRow, row)
            }
        }
        guard maxX >= 0 else { return nil }
        // Rows in memory run top to bottom.
        return CGRect(x: minX, y: size - 1 - maxRow, width: maxX - minX + 1, height: maxRow - minRow + 1)
    }

    private static var badgeArtwork: NSImage? {
        Bundle.main.url(forResource: "ProxyBadge", withExtension: "png").flatMap(NSImage.init(contentsOf:))
    }

    private static func scaled(_ image: CGImage, to size: Int) -> CGImage? {
        guard let context = makeContext(size: size) else { return nil }
        context.interpolationQuality = .high
        context.draw(image, in: CGRect(x: 0, y: 0, width: size, height: size))
        return context.makeImage()
    }

    private static func makeContext(size: Int) -> CGContext? {
        CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0,
                  space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    }
}
