import DMClient
import DMLocalization
import SwiftUI

/// The transfers of a window, one `TransferBadge` each, with the rows beyond `TransferList.visibleCount` summarized.
public struct TransferListView: View {
    private let list: TransferList

    public init(list: TransferList) {
        self.list = list
    }

    public var body: some View {
        VStack(spacing: 6) {
            ForEach(list.visible) { entry in
                TransferBadge(update: entry.update, onCancel: entry.cancel)
            }
            let hiddenCount = list.hidden.count
            if hiddenCount > 0 {
                HStack(spacing: 10) {
                    Text(L10n.text("\(hiddenCount) more transfers"))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    Spacer(minLength: 0)
                    Button(action: list.cancelHidden) {
                        Image(systemName: "xmark.circle.fill")
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .help(L10n.text("Cancel All"))
                    .accessibilityLabel(L10n.text("Cancel All"))
                }
                .padding(12)
                .frame(width: 280, alignment: .leading)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
                .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(.separator))
            }
        }
        .animation(.default, value: list.entries.map(\.id))
    }
}
