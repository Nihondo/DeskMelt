import DMFileTransfer
import DMLocalization
import DMProtocol
import SwiftUI

/// Progress of a file transfer over a remote window, and how it ended. The last report stays for a few seconds.
public struct TransferBadge: View {
    private let update: FileTransferUpdate
    private let onCancel: () -> Void

    public init(update: FileTransferUpdate, onCancel: @escaping () -> Void) {
        self.update = update
        self.onCancel = onCancel
    }

    public var body: some View {
        HStack(spacing: 10) {
            Image(systemName: symbol)
                .foregroundStyle(tint)
                .imageScale(.large)
            VStack(alignment: .leading, spacing: 4) {
                Text(title)
                    .font(.callout)
                    .lineLimit(2)
                    .fixedSize(horizontal: false, vertical: true)
                if !update.isFinal && update.phase != .queued {
                    ProgressView(value: update.fraction)
                        .progressViewStyle(.linear)
                }
            }
            if !update.isFinal && update.transferID != 0 {
                Button(action: onCancel) {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .help(L10n.text("Cancel"))
                .accessibilityLabel(L10n.text("Cancel"))
            }
        }
        .padding(12)
        .frame(width: 280, alignment: .leading)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(.separator))
        .accessibilityElement(children: .combine)
    }

    private var symbol: String {
        switch update.phase {
        case .queued: "clock"
        case .waiting, .transferring: update.direction == .sending ? "arrow.up.doc" : "arrow.down.doc"
        case .finished(.cancelled): "xmark.circle"
        case .finished: "checkmark.circle"
        case .failed: "exclamationmark.triangle"
        }
    }

    private var tint: Color {
        switch update.phase {
        case .failed: .orange
        case .finished(.cancelled): .secondary
        case .finished: .green
        case .queued: .secondary
        case .waiting, .transferring: .accentColor
        }
    }

    private var title: String {
        let name = update.name
        switch update.phase {
        case .queued:
            return L10n.text("Waiting to send \(name)")
        case .waiting, .transferring:
            return update.direction == .sending ? L10n.text("Sending \(name)…") : L10n.text("Receiving \(name)…")
        case .finished(.dropped):
            return L10n.text("Dropped \(name)")
        case .finished(.saved(let folderName)):
            return L10n.text("Saved \(name) in \(folderName)")
        case .finished(.received):
            return L10n.text("Received \(name)")
        case .finished(.failed(let reason)), .failed(let reason):
            return L10n.text("Could not send \(name): \(reason)")
        case .finished(.cancelled):
            return L10n.text("Cancelled")
        }
    }
}
