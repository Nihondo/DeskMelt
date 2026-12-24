import DMClient
import DMLocalization
import ImageIO
import Observation
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// Owns a single picture request and its preview. Saving and sharing use unchanged PNG bytes; only the preview is decoded.
@MainActor @Observable
final class WindowPictureModel {
    struct Picture: Identifiable, Sendable {
        let id: UUID
        let url: URL
        let preview: Data
        let title: String
        let width: Int
        let height: Int
    }

    private(set) var pending: UUID?
    private(set) var picture: Picture?
    var error: String?
    @ObservationIgnored private var isValid: (() -> Bool)?

    init() {
        // An interrupted export leaves only our own cache behind, never a user's saved copy.
        DispatchQueue.global(qos: .utility).async {
            let cutoff = Date().addingTimeInterval(-24 * 3600)
            for folder in (try? FileManager.default.contentsOfDirectory(at: Self.root, includingPropertiesForKeys: [.contentModificationDateKey])) ?? [] {
                if let date = try? folder.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate,
                   date < cutoff { try? FileManager.default.removeItem(at: folder) }
            }
        }
    }

    func take(from surface: RemoteSurface, isValid: @escaping () -> Bool, ready: @escaping (Picture) -> Void) {
        guard pending == nil, picture == nil else { return }
        guard let request = surface.onScreenshotRequest else {
            error = ScreenshotError.unsupported.message
            return
        }
        let id = UUID()
        let title = surface.title
        pending = id
        self.isValid = isValid
        request { [weak self] result in
            guard let self, self.pending == id, isValid() else {
                if case .success(let url) = result { Self.discardReceived(url) }
                self?.cancelIfInvalid()
                return
            }
            switch result {
            case .failure(let error):
                self.pending = nil
                self.isValid = nil
                self.error = error.message
            case .success(let url):
                Task { [weak self] in
                    let prepared = await Task.detached(priority: .userInitiated) { () -> Result<Picture, ScreenshotError> in
                        do { return .success(try Self.prepare(url, id: id, title: title)) }
                        catch let error as ScreenshotError { return .failure(error) }
                        catch { return .failure(.failed(error.localizedDescription)) }
                    }.value
                    guard let self, self.pending == id, isValid() else {
                        if case .success(let picture) = prepared { Self.discard(picture) }
                        self?.cancelIfInvalid()
                        return
                    }
                    self.pending = nil
                    self.isValid = nil
                    switch prepared {
                    case .success(let picture): self.picture = picture; ready(picture)
                    case .failure(let error): self.error = error.message
                    }
                }
            }
        }
    }

    func cancel() { pending = nil; isValid = nil }
    func cancelIfInvalid() { if let isValid, !isValid() { cancel() } }

    /// Called after the preview is dismissed, when neither Files nor the share sheet can still need the source.
    func finishPresentation() {
        if let picture { Self.discard(picture) }
        picture = nil
    }

    private nonisolated static var root: URL {
        FileManager.default.temporaryDirectory.appending(path: "DeskMelt/WindowPictures", directoryHint: .isDirectory)
    }

    private nonisolated static func prepare(_ url: URL, id: UUID, title: String) throws -> Picture {
        defer { removeReceived(url) }
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
              CGImageSourceGetType(source) as String? == UTType.png.identifier,
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = properties[kCGImagePropertyPixelWidth] as? Int,
              let height = properties[kCGImagePropertyPixelHeight] as? Int, width > 0, height > 0,
              let thumbnail = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: 1600,
                kCGImageSourceShouldCacheImmediately: true,
              ] as CFDictionary) else { throw ScreenshotError.failed(L10n.text("The picture did not arrive.")) }
        let preview = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(preview, UTType.png.identifier as CFString, 1, nil) else {
            throw ScreenshotError.failed(L10n.text("The picture did not arrive."))
        }
        CGImageDestinationAddImage(destination, thumbnail, nil)
        guard CGImageDestinationFinalize(destination) else { throw ScreenshotError.failed(L10n.text("The picture did not arrive.")) }
        let directory = root.appending(path: id.uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        do {
            let file = directory.appending(path: filename(title: title))
            try FileManager.default.copyItem(at: url, to: file)
            return Picture(id: id, url: file, preview: preview as Data, title: title, width: width, height: height)
        } catch {
            try? FileManager.default.removeItem(at: directory)
            throw error
        }
    }

    private nonisolated static func filename(title: String) -> String {
        let cleaned = title.components(separatedBy: .controlCharacters).joined(separator: " ")
            .replacingOccurrences(of: "/", with: "-").replacingOccurrences(of: ":", with: "-")
            .replacingOccurrences(of: "\\", with: "-")
        var name = ""
        for character in cleaned {
            if name.utf8.count + String(character).utf8.count > 120 { break }
            name.append(character)
        }
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "yyyy-MM-dd HHmmss"
        return "DeskMelt \(name) \(formatter.string(from: Date())).png"
    }

    private nonisolated static func removeReceived(_ url: URL) {
        let folder = url.deletingLastPathComponent()
        let ownsFolder = folder.deletingLastPathComponent().lastPathComponent == "Incoming"
        try? FileManager.default.removeItem(at: ownsFolder ? folder : url)
    }

    private nonisolated static func discardReceived(_ url: URL) {
        DispatchQueue.global(qos: .utility).async { removeReceived(url) }
    }

    private nonisolated static func discard(_ picture: Picture) {
        DispatchQueue.global(qos: .utility).async { try? FileManager.default.removeItem(at: picture.url.deletingLastPathComponent()) }
    }
}

/// The preview uses a small thumbnail; saving and sharing both use the unchanged server PNG.
struct WindowPictureView: View {
    let picture: WindowPictureModel.Picture
    let close: () -> Void
    @State private var isSaving = false
    @State private var document: WindowPictureDocument?
    @State private var saveError: String?

    var body: some View {
        NavigationStack {
            VStack(spacing: 16) {
                if let image = UIImage(data: picture.preview) {
                    Image(uiImage: image).resizable().scaledToFit()
                        .accessibilityLabel(picture.title)
                        .accessibilityIdentifier("WindowPicturePreview")
                }
                Text("\(picture.width) × \(picture.height)")
                    .font(.caption).foregroundStyle(.secondary)
                    .accessibilityIdentifier("WindowPictureSize")
                HStack(spacing: 24) {
                    Button {
                        do { document = try WindowPictureDocument(url: picture.url); isSaving = true }
                        catch { saveError = error.localizedDescription }
                    } label: { Label(L10n.text("Save to Files…"), systemImage: "folder") }
                        .accessibilityIdentifier("SaveWindowPicture")
                    ShareLink(item: picture.url) { Label(L10n.text("Share…"), systemImage: "square.and.arrow.up") }
                        .accessibilityIdentifier("ShareWindowPicture")
                }
                .buttonStyle(.bordered)
            }
            .padding()
            .navigationTitle(L10n.text("Window Picture"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(L10n.text("Done"), action: close).accessibilityIdentifier("CloseWindowPicture")
                }
            }
        }
        .fileExporter(isPresented: $isSaving, document: document, contentType: .png,
                      defaultFilename: picture.url.deletingPathExtension().lastPathComponent) { result in
            switch result {
            case .success(let url):
                #if DEBUG
                WindowPictureProbe.verifyExport(source: picture.url, urls: [url])
                #endif
                break
            case .failure(let error):
                let error = error as NSError
                if error.domain != NSCocoaErrorDomain || error.code != NSUserCancelledError { saveError = error.localizedDescription }
            }
        }
        .alert(L10n.text("The picture could not be saved."),
               isPresented: Binding(get: { saveError != nil }, set: { if !$0 { saveError = nil } })) {
            Button(L10n.text("OK")) { saveError = nil }
        } message: { Text(saveError ?? "") }
    }
}

/// FileDocument writes the original PNG bytes; the system owns export coordination and its success/error callback.
private struct WindowPictureDocument: FileDocument {
    static let readableContentTypes: [UTType] = [.png]
    let data: Data

    init(url: URL) throws { data = try Data(contentsOf: url, options: .mappedIfSafe) }
    init(configuration: ReadConfiguration) throws {
        guard let data = configuration.file.regularFileContents else { throw CocoaError(.fileReadCorruptFile) }
        self.data = data
    }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: data)
    }
}
