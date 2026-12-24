import AppKit
import DMLocalization
import DMTheme
import DMTransport
import Foundation
import Observation
import SwiftUI
import Synchronization

/// The six-digit code shown while the "Pair with Code" window is open (G-94). A client that sends it in `hello` is let in
/// once and gets the pairing code in `helloAck`. There is a code only while the window is open.
enum OneTimePairing {
    struct Shown: Sendable {
        var code: OneTimePairingCode
        /// Set once the client that used the code was let in.
        var pairedDevice: String?
    }

    /// Opened, renewed and closed by `OneTimePairingDisplay` on the main actor; checked by `ClientSession` on its queue.
    static let shown = Mutex<Shown?>(nil)

    static func now() -> Double { ProcessInfo.processInfo.systemUptime }

    /// A code that passes is used up at once, even if the Tailscale user check refuses the client afterwards: two
    /// clients can never both come in with it.
    static func check(_ candidate: String) -> OneTimePairingCode.Outcome {
        shown.withLock { shown in
            guard var current = shown else { return .notShown }
            let outcome = current.code.check(candidate, now: now())
            shown = current
            return outcome
        }
    }

    /// The client that used the code was let in (`deviceName`) or refused (nil, which closes the window).
    static func finish(deviceName: String?) {
        shown.withLock { shown in
            guard shown?.code.isUsed == true else { return }
            if let deviceName { shown?.pairedDevice = deviceName } else { shown = nil }
        }
    }

    /// What a client is told when its six digits do not pass.
    static func refusal(for outcome: OneTimePairingCode.Outcome) -> String {
        switch outcome {
        case .expired:
            L10n.text("The code has expired. Show a new code in DeskMelt Server on the remote machine.")
        case .tooManyAttempts:
            L10n.text("Too many wrong codes. Show a new code in DeskMelt Server on the remote machine.")
        case .notShown:
            L10n.text("No code is shown. Open “Pair with Code” in DeskMelt Server on the remote machine.")
        case .wrong, .accepted:
            L10n.text("The code is incorrect. Check the six digits shown in DeskMelt Server on the remote machine.")
        }
    }
}

/// What the "Pair with Code" window shows. Opening it makes a code, closing it drops the code.
@MainActor @Observable
final class OneTimePairingDisplay {
    enum Phase: Equatable {
        case showing
        case locked
        case paired(String)
    }

    private(set) var phase = Phase.showing
    private(set) var code = ""
    /// Whole seconds until the code is replaced.
    private(set) var remaining = 0
    /// The window should close: the code was used, the window was open too long, or the pairing code was replaced.
    private(set) var isFinished = false
    @ObservationIgnored private var ticker: Task<Void, Never>?
    @ObservationIgnored private var generation = 0

    func open() {
        generation += 1
        isFinished = false
        let shown = OneTimePairingCode(now: OneTimePairing.now())
        OneTimePairing.shown.withLock { $0 = OneTimePairing.Shown(code: shown) }
        show(shown)
        ticker?.cancel()
        ticker = Task { [weak self] in
            while true {
                try? await Task.sleep(for: .milliseconds(250))
                // A cancelled sleep returns at once: one more tick would find no code and finish, and the next window
                // opened would be closed again by that `isFinished`.
                guard !Task.isCancelled else { return }
                self?.tick()
            }
        }
    }

    func close() {
        // The two seconds' wait after a pairing belongs to the window that is closing (review R18, 2026-12-17).
        generation += 1
        ticker?.cancel()
        ticker = nil
        OneTimePairing.shown.withLock { $0 = nil }
    }

    private func tick() {
        let now = OneTimePairing.now()
        let current = OneTimePairing.shown.withLock { shown -> OneTimePairing.Shown? in
            shown?.code.renewIfDue(now: now)
            return shown
        }
        guard let current else { return finish() }
        if case .paired = phase { return }
        if let device = current.pairedDevice {
            phase = .paired(device)
            let generation = generation
            Task { [weak self] in
                try? await Task.sleep(for: .seconds(2))
                guard let self, self.generation == generation else { return }
                self.finish()
            }
            return
        }
        if current.code.isOpenTooLong(now: now) { return finish() }
        show(current.code)
    }

    private func show(_ shown: OneTimePairingCode) {
        phase = shown.isLocked ? .locked : .showing
        code = shown.code
        remaining = Int(shown.remaining(now: OneTimePairing.now()).rounded(.up))
    }

    private func finish() {
        close()
        isFinished = true
    }
}

/// The "Pair with Code" window: six large digits, the seconds until they change and a button for a new code.
struct OneTimePairingView: View {
    static let windowID = "pair-with-code"

    let display: OneTimePairingDisplay
    @Environment(\.dismissWindow) private var dismissWindow

    var body: some View {
        VStack(spacing: 14) {
            switch display.phase {
            case .showing:
                Text(L10n.text("Enter this code in DeskMelt on your other device."))
                    .font(.callout)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                Text(Self.spaced(display.code))
                    .font(.system(size: 44, weight: .semibold, design: .monospaced))
                    .monospacedDigit()
                    .textSelection(.enabled)
                    .accessibilityIdentifier("OneTimePairingCode")
                ProgressView(value: Double(display.remaining), total: OneTimePairingCode.lifetime)
                    .tint(DeskMeltTheme.brand)
                Text(L10n.text("New code in \(display.remaining) s"))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
            case .locked:
                Label(L10n.text("Too many wrong codes."), systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(DeskMeltTheme.warning)
            case .paired(let device):
                Label(L10n.text("Paired with \(device)."), systemImage: "checkmark.circle.fill")
                    .foregroundStyle(DeskMeltTheme.success)
                    .font(.headline)
            }
            if !Self.isPaired(display.phase) {
                Button(L10n.text("Show New Code")) { display.open() }
                    .accessibilityIdentifier("OneTimePairingNewCode")
            }
        }
        .padding(24)
        .frame(width: 320)
        .onAppear {
            display.open()
            NSApp.activate()
        }
        .onDisappear { display.close() }
        .onChange(of: display.isFinished) { _, isFinished in
            if isFinished { dismissWindow(id: Self.windowID) }
        }
    }

    private static func isPaired(_ phase: OneTimePairingDisplay.Phase) -> Bool {
        if case .paired = phase { return true }
        return false
    }

    /// "123 456": easier to read out and to type.
    private static func spaced(_ code: String) -> String {
        guard code.count == 6 else { return code }
        return "\(code.prefix(3)) \(code.suffix(3))"
    }
}

/// Opens the "Pair with Code" window (or brings it to the front).
struct PairWithCodeButton<Label: View>: View {
    @ViewBuilder let label: Label
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button {
            openWindow(id: OneTimePairingView.windowID)
            NSApp.activate()
        } label: { label }
    }
}
