import Testing

/// G-48: the lock can lift while the lock-screen password is typed; nothing may be typed after that, and never Return.
struct UnlockTypingTests {
    /// Runs the typing; the lock lifts after `lockedChecks` answers of "locked".
    private func run(_ password: String, lockedChecks: Int) -> (outcome: UnlockTyping.Outcome, typed: [String], returns: Int) {
        var remaining = lockedChecks
        var typed: [String] = []
        var returns = 0
        let outcome = UnlockTyping.run(
            password: password,
            isLocked: {
                guard remaining > 0 else { return false }
                remaining -= 1
                return true
            },
            typeCharacter: { typed.append($0) },
            pressReturn: { returns += 1 })
        return (outcome, typed, returns)
    }

    @Test func staysLockedTypesEverythingAndPressesReturn() {
        let result = run("abc", lockedChecks: .max)
        #expect(result.outcome == .submitted)
        #expect(result.typed == ["a", "b", "c"])
        #expect(result.returns == 1)
    }

    @Test func liftingMidwayStopsTypingAndSkipsReturn() {
        // Checks: before "a" and "b" say locked, before "c" the lock is gone.
        let result = run("abcd", lockedChecks: 2)
        #expect(result.outcome == .stoppedUnlocked(typedCount: 2))
        #expect(result.typed == ["a", "b"])
        #expect(result.returns == 0)
    }

    @Test func liftingBeforeTheFirstCharacterTypesNothing() {
        let result = run("abc", lockedChecks: 0)
        #expect(result.outcome == .stoppedUnlocked(typedCount: 0))
        #expect(result.typed.isEmpty)
        #expect(result.returns == 0)
    }

    @Test func liftingAfterTheLastCharacterSkipsReturn() {
        // The check before Return is the fourth one.
        let result = run("abc", lockedChecks: 3)
        #expect(result.outcome == .stoppedUnlocked(typedCount: 3))
        #expect(result.typed == ["a", "b", "c"])
        #expect(result.returns == 0)
    }

    @Test func charactersAreTypedWhole() {
        let result = run("a😀e\u{301}", lockedChecks: .max)
        #expect(result.typed == ["a", "😀", "e\u{301}"])
        #expect(result.returns == 1)
    }
}
