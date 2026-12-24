import Foundation

/// A hint shown once, the first time something happens (G-76). The raw values are what `ClientSettings.seenHints` keeps.
public enum OnboardingHint: String, Sendable, CaseIterable {
    /// iPad, iPhone and Android: the first window on the stage (touch mode, long press, the "…" menu, the shortcut sheet).
    case stageFirstOpen = "stage.firstOpen"
    /// Mac and Windows: the first remote window (the DeskMelt menu, reserved shortcuts, the shortcut sheet).
    case windowFirstOpen = "window.firstOpen"
    /// iPad, iPhone and Android: the first time the key palette shows (reordering it, its profiles).
    case keyPaletteFirstShow = "keyPalette.firstShow"
    /// Every client: the first time a connected server's screen lists its windows or apps (launching an app by tapping or
    /// clicking it, the long-press / right-click menus of the cards).
    case serverFirstShow = "server.firstShow"
}

/// What can show a hint.
public enum OnboardingEvent: String, Sendable, CaseIterable {
    case stageOpened
    case windowOpened
    case keyPaletteShown
    case serverShown
}

/// What opens by itself at launch, first.
public enum OnboardingLaunchSheet: String, Sendable {
    case welcome
    case identifyKeyboard
}

// parity: P-onboarding
/// The welcome tutorial and hint rules (`Tests/Fixtures/onboarding/cases.json`, the same as `dm-client-core/src/onboarding.rs`).
public enum OnboardingRule {
    /// The launch argument UI tests pass so that the tutorial does not cover what they test.
    public static let suppressArgument = "-DMNoWelcome"

    /// Whether the welcome tutorial opens at launch.
    public static func showsWelcome(showsWelcomeOnLaunch: Bool, isSuppressed: Bool) -> Bool {
        showsWelcomeOnLaunch && !isSuppressed
    }

    /// What opens first at launch: the tutorial before "Identify Keyboard", which is asked once the tutorial is closed.
    public static func firstLaunchSheet(showsWelcome: Bool, asksWhichKeyboard: Bool) -> OnboardingLaunchSheet? {
        if showsWelcome { return .welcome }
        return asksWhichKeyboard ? .identifyKeyboard : nil
    }

    /// The hint `event` shows, if it has not been shown yet.
    public static func hint(for event: OnboardingEvent, seenHints: [String]) -> OnboardingHint? {
        let hint: OnboardingHint = switch event {
        case .stageOpened: .stageFirstOpen
        case .windowOpened: .windowFirstOpen
        case .keyPaletteShown: .keyPaletteFirstShow
        case .serverShown: .serverFirstShow
        }
        return seenHints.contains(hint.rawValue) ? nil : hint
    }

    /// `seenHints` once `hint` was shown: added at the end, once. Names this build does not know stay.
    public static func marking(_ hint: OnboardingHint, seen seenHints: [String]) -> [String] {
        seenHints.contains(hint.rawValue) ? seenHints : seenHints + [hint.rawValue]
    }
}
