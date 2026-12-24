/// System shortcuts that can be sent to the remote machine instead of being left to this device (Mac client settings).
/// Shortcuts with ⌃⌥⌘ are not in a group: they always stay with DeskMelt (`KeyForwardingPolicy.isReserved`).
public enum SystemShortcut: String, Sendable, CaseIterable {
    /// ⌃Space, ⌃⌥Space: the input source (the remote machine's input method switches, not this device's).
    case inputSource
    /// ⌘Tab, ⌘⇧Tab.
    case appSwitcher
    /// ⌘Space, ⌥⌘Space.
    case spotlight
    /// ⌃ with the arrow keys, and ⌃ with 1 … 9: Mission Control and Spaces (on a Windows server ⌃ is the Windows key, so
    /// these are Win+arrows and Win+1 … 9).
    case missionControl
    /// ⌘⇧3, ⌘⇧4, ⌘⇧5, ⌘⇧6, also with ⌃.
    case screenshot

    /// The keys of the shortcut as key caps for the settings, one array for each way of pressing it: the modifiers (⌃⌥⇧⌘) and
    /// then the key. Language independent: the row's text says what the shortcut does.
    public var keyCaps: [[String]] {
        switch self {
        case .inputSource: [["⌃", "Space"]]
        case .appSwitcher: [["⌘", "Tab"]]
        case .spotlight: [["⌘", "Space"]]
        case .missionControl: [["⌃", "←→↑↓"], ["⌃", "1–9"]]
        case .screenshot: [["⌘", "⇧", "3"], ["⌘", "⇧", "4"], ["⌘", "⇧", "5"]]
        }
    }
}

/// Where a system shortcut goes (G-66): the one choice the settings screen shows for the two sets stored in
/// `ClientSettings` (`windowShortcutsSentToRemote`, `displayShortcutsSentToRemote`).
public enum ShortcutScope: String, Sendable, CaseIterable {
    /// Stays with this device, in windows and in entire screens.
    case local
    /// Goes to the remote machine from a window that shows a whole display only.
    case entireScreen
    /// Goes to the remote machine from every window.
    case always
}

/// Which key presses stay on the client while a remote window is key.
/// Remote windows sit among local ones, so switching apps and Spaces remains a local action.
///
/// The Mac client takes keys with two event taps: one for DeskMelt's own process, which only sees keys that the system
/// and other apps did not use as shortcuts, and one ahead of the system for the `sentShortcuts` the user chose to send.
public struct KeyForwardingPolicy: Sendable, Equatable {
    private static let tab: UInt16 = 0x30
    private static let space: UInt16 = 0x31
    private static let arrows: ClosedRange<UInt16> = 0x7B...0x7E
    private static let screenshotDigits: Set<UInt16> = [0x14, 0x15, 0x17, 0x16]  // 3, 4, 5, 6
    /// The digit keys 1 … 9 ("Switch to Desktop N").
    private static let desktopDigits: Set<UInt16> = [0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1A, 0x1C, 0x19]

    /// Shortcuts taken ahead of the system and sent to the remote machine.
    public var sentShortcuts: Set<SystemShortcut>

    public init(sentShortcuts: Set<SystemShortcut>) {
        self.sentShortcuts = sentShortcuts
    }

    /// A fixed list for devices that cannot take keys ahead of the system (iPad), and what the Mac did before its
    /// settings: ⌘Tab, ⌘Space and ⌃ with the arrow keys stay local; the input source and screenshots are sent.
    public static let standard = KeyForwardingPolicy(sentShortcuts: [.inputSource, .screenshot])

    /// The iPad's fixed list: ⌘Tab and ⌘Space stay with the device (iPadOS takes them first anyway), everything else is sent,
    /// including ⌃ with the arrow keys and ⌃ with 1 … 9, which iPadOS does not use (there are no Spaces to switch).
    public static let tablet = KeyForwardingPolicy(sentShortcuts: [.inputSource, .screenshot, .missionControl])

    /// ⌃⌥⌘ combinations are reserved for DeskMelt's own shortcuts.
    public static func isReserved(keyCode: UInt16, modifiers: UInt64) -> Bool {
        modifiers & ModifierKey.controlMask != 0 && modifiers & ModifierKey.optionMask != 0
            && modifiers & ModifierKey.commandMask != 0
    }

    /// The group of system shortcuts a key press belongs to, if any. Reserved combinations belong to none.
    public static func shortcut(keyCode: UInt16, modifiers: UInt64) -> SystemShortcut? {
        guard !isReserved(keyCode: keyCode, modifiers: modifiers) else { return nil }
        let command = modifiers & ModifierKey.commandMask != 0
        let control = modifiers & ModifierKey.controlMask != 0
        let option = modifiers & ModifierKey.optionMask != 0
        let shift = modifiers & ModifierKey.shiftMask != 0
        if control && !command && keyCode == space { return .inputSource }
        if command && !control && keyCode == tab { return .appSwitcher }
        if command && !control && keyCode == space { return .spotlight }
        if control && !command && arrows.contains(keyCode) { return .missionControl }
        if control && !command && !option && !shift && desktopDigits.contains(keyCode) { return .missionControl }
        if command && shift && !option && screenshotDigits.contains(keyCode) { return .screenshot }
        return nil
    }

    /// F1 … F20: the system and apps can use these on their own as shortcuts.
    private static let functionKeys: Set<UInt16> = [
        0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F, 0x69, 0x6B, 0x71, 0x6A, 0x40, 0x4F, 0x50, 0x5A,
    ]

    /// A key the system cannot use as a shortcut: no ⌘, ⌃, ⌥ or fn (which arrows and the like carry), and not a
    /// function key. Typing, Kana and Eisu are such keys. The Mac client takes them ahead of the system like any
    /// text input, as it did before the process tap: only combinations and function keys need the process tap to
    /// find out what the system left over.
    public static func isPlain(keyCode: UInt16, modifiers: UInt64) -> Bool {
        let shortcutModifiers = ModifierKey.commandMask | ModifierKey.controlMask | ModifierKey.optionMask | ModifierKey.functionMask
        return modifiers & shortcutModifiers == 0 && !functionKeys.contains(keyCode)
    }

    /// Whether a modifier's `flagsChanged` is kept from the server: the Globe key (fn, 0x3F). It is the Mac's own key for
    /// the emoji picker, dictation and switching the input source, so it acts on this Mac and nowhere else (G-63): the
    /// server's input method is switched with かな / 英数 / 半角/全角 and ⌃Space. fn stays in the flags of the arrows and
    /// the like that carry it.
    public static func staysOnThisMac(modifierKeyCode keyCode: UInt16) -> Bool {
        keyCode == 0x3F
    }

    /// Whether a modifier change (`flagsChanged`) is sent to the server: only one of a modifier key, and not the Globe key.
    /// macOS also hands an app a `flagsChanged` of key code 0 now and then as it switches apps (⌘Tab); a Mac server typed
    /// that as a release of `a` with no press (G-88), since it posts a modifier change as a key event of its key code.
    public static func sendsModifierChange(keyCode: UInt16) -> Bool {
        ModifierKey.mask(forKeyCode: keyCode) != nil && !staysOnThisMac(modifierKeyCode: keyCode)
    }

    /// Whether the key is taken ahead of the system and sent: one of `sentShortcuts`, never a reserved combination.
    public func takesAheadOfSystem(keyCode: UInt16, modifiers: UInt64) -> Bool {
        Self.shortcut(keyCode: keyCode, modifiers: modifiers).map(sentShortcuts.contains) ?? false
    }

    /// For a device that decides from a fixed list: reserved combinations and the shortcuts not in `sentShortcuts`.
    public func isLocal(keyCode: UInt16, modifiers: UInt64) -> Bool {
        if Self.isReserved(keyCode: keyCode, modifiers: modifiers) { return true }
        guard let shortcut = Self.shortcut(keyCode: keyCode, modifiers: modifiers) else { return false }
        return !sentShortcuts.contains(shortcut)
    }
}
