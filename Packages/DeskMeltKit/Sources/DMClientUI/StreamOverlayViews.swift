import DMClient
import DMTheme
import SwiftUI

/// The statistics of a remote window, drawn over its video: a glass panel with a labelled line per source.
/// Values that need attention are tinted.
public struct StatisticsOverlay: View {
    let content: OverlayContent

    public init(content: OverlayContent) {
        self.content = content
    }

    public var body: some View {
        if content.isCompact, let summary = content.summary {
            Text(summary.text)
                .font(.system(size: 11, weight: .medium, design: .monospaced))
                .foregroundStyle(color(summary.severity))
                .lineLimit(1)
                .fixedSize()
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(Color.black.opacity(0.55), in: Capsule())
                .accessibilityIdentifier("StatisticsSummary")
        } else if !content.lines.isEmpty {
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 8, verticalSpacing: 3) {
                ForEach(content.lines) { line in
                    GridRow {
                        Text(line.label.uppercased())
                            .font(.system(size: 9, weight: .bold))
                            .foregroundStyle(Color.white.opacity(0.55))
                        Text(line.text)
                            .font(.system(size: 11, weight: .medium, design: .monospaced))
                            .foregroundStyle(color(line.severity))
                            .lineLimit(1)
                            .fixedSize()
                    }
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(Color.black.opacity(0.55), in: RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.medium))
            .overlay(RoundedRectangle(cornerRadius: DeskMeltTheme.Radius.medium).strokeBorder(Color.white.opacity(0.08)))
            .environment(\.colorScheme, .dark)
        }
    }

    private func color(_ severity: OverlayContent.Severity) -> Color {
        switch severity {
        case .normal: Color.white
        case .warning: Color(red: 1, green: 0.75, blue: 0.3)
        case .critical: Color(red: 1, green: 0.45, blue: 0.4)
        }
    }
}

extension OverlayCorner {
    public var alignment: Alignment {
        switch self {
        case .topLeading: .topLeading
        case .topTrailing: .topTrailing
        case .bottomLeading: .bottomLeading
        case .bottomTrailing: .bottomTrailing
        }
    }
}

/// A message in the middle of a remote window (reconnecting, locked), with an optional action.
public struct StatusOverlay: View {
    public enum Kind: Sendable {
        case reconnecting
        case locked
        case other
    }

    let text: String
    let kind: Kind
    let action: (title: String, perform: () -> Void)?
    /// A quieter second button beside `action` (M-20: Open Entire Screen beside Unlock…).
    let secondaryAction: (title: String, perform: () -> Void)?

    public init(text: String, kind: Kind, action: (title: String, perform: () -> Void)? = nil,
                secondaryAction: (title: String, perform: () -> Void)? = nil) {
        self.text = text
        self.kind = kind
        self.action = action
        self.secondaryAction = secondaryAction
    }

    public var body: some View {
        VStack(spacing: 12) {
            icon
            Text(text)
                .font(.headline)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 360)
                // Wraps instead of ending in "…" where the card is sized to its ideal size (the Mac's `fittingSize`).
                .fixedSize(horizontal: false, vertical: true)
            if let action, let secondaryAction {
                // Side by side, the main button first; one above the other where the card is too narrow.
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 12) { buttons(action, secondaryAction) }
                    VStack(spacing: 10) { buttons(action, secondaryAction) }
                }
            } else if let action {
                Button(action.title, action: action.perform)
                    .buttonStyle(.brand)
            }
        }
        .padding(.horizontal, 28)
        .padding(.vertical, 22)
        .glassBackground(cornerRadius: DeskMeltTheme.Radius.card)
        .shadow(color: .black.opacity(0.25), radius: 18, y: 6)
    }

    @ViewBuilder
    private func buttons(_ action: (title: String, perform: () -> Void), _ secondary: (title: String, perform: () -> Void)) -> some View {
        Button(action.title, action: action.perform)
            .buttonStyle(.brand)
        Button(secondary.title, action: secondary.perform)
            .buttonStyle(.bordered)
            .controlSize(.large)
    }

    @ViewBuilder
    private var icon: some View {
        switch kind {
        case .reconnecting:
            ProgressView().controlSize(.regular)
        case .locked:
            Image(systemName: "lock.fill")
                .font(.system(size: 22, weight: .semibold))
                .foregroundStyle(Color.white)
                .frame(width: 44, height: 44)
                .background(DeskMeltTheme.brandGradient, in: RoundedRectangle(cornerRadius: 11))
        case .other:
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.title)
                .foregroundStyle(DeskMeltTheme.warning)
        }
    }
}
