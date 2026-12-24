import DMInput

/// The order of the lock-screen password typing (G-48): the lock can lift while the password is typed (Touch ID, an
/// Apple Watch, someone at the Mac), and every character or Return after that would go to the front app. The lock is
/// checked before each character and before Return. The check and the posting are not atomic, so one character may
/// still slip through, but never Return after the lock has lifted.
enum UnlockTyping {
    enum Outcome: Equatable {
        /// Every character was typed and Return was pressed.
        case submitted
        /// The screen was not locked any more before `typedCount` characters were typed; Return was not pressed.
        case stoppedUnlocked(typedCount: Int)
    }

    /// - Parameters:
    ///   - isLocked: Asked before every character and before Return.
    ///   - typeCharacter: Types one character.
    ///   - pressReturn: Presses and releases Return.
    static func run(password: String, isLocked: () -> Bool, typeCharacter: (String) -> Void,
                    pressReturn: () -> Void) -> Outcome {
        var typedCount = 0
        for character in UnicodeTyping.chunks(of: password, maximumUnits: 1) {
            guard isLocked() else { return .stoppedUnlocked(typedCount: typedCount) }
            typeCharacter(character)
            typedCount += 1
        }
        guard isLocked() else { return .stoppedUnlocked(typedCount: typedCount) }
        pressReturn()
        return .submitted
    }
}
