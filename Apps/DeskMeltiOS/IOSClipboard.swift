import DMClient
import DMProtocol
import UIKit
import UniformTypeIdentifiers

/// The general pasteboard. What the remote Mac copies is written here, but reading what other apps copied shows a
/// permission alert on iOS, so nothing is read on its own: the stage's Paste button (`UIPasteControl`, which reads
/// without an alert) sends what the user chose (`content(from:)`).
@MainActor
final class IOSClipboard: ClipboardAccess {
    /// The same kinds as the Mac's `PasteboardBridge`, in order of preference.
    static let types: [UTType] = [.utf8PlainText, .rtf, .png, .tiff]

    var changeCount: Int { UIPasteboard.general.changeCount }

    func read() -> ClipboardContent? { nil }

    func write(_ content: ClipboardContent) -> Int {
        let item = Dictionary(content.representations.map { ($0.type, $0.data as Any) }, uniquingKeysWith: { first, _ in first })
        UIPasteboard.general.setItems([item])
        return UIPasteboard.general.changeCount
    }

    /// The first pasted item in the kinds the Mac takes; other images (JPEG, HEIC) become PNG.
    static func content(from providers: [NSItemProvider]) async -> ClipboardContent? {
        guard let provider = providers.first else { return nil }
        var representations: [ClipboardContent.Representation] = []
        for type in types where provider.hasItemConformingToTypeIdentifier(type.identifier) {
            if let data = await data(of: provider, type: type) {
                representations.append(ClipboardContent.Representation(type: type.identifier, data: data))
            }
        }
        if representations.isEmpty, provider.hasItemConformingToTypeIdentifier(UTType.image.identifier),
           let data = await data(of: provider, type: .image), let png = UIImage(data: data)?.pngData() {
            representations.append(ClipboardContent.Representation(type: UTType.png.identifier, data: png))
        }
        let content = ClipboardContent(representations: representations)
        guard !representations.isEmpty, content.byteCount <= ClipboardContent.maxBytes else { return nil }
        return content
    }

    private static func data(of provider: NSItemProvider, type: UTType) async -> Data? {
        await withCheckedContinuation { continuation in
            _ = provider.loadDataRepresentation(for: type) { data, _ in continuation.resume(returning: data) }
        }
    }
}
