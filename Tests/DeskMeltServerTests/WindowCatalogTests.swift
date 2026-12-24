import ApplicationServices
import DMProtocol
import Foundation
import Testing


/// Which windows of a streamed app are a part of it (a child stream) and which are windows of their own.
struct WindowCatalogTests {
    private typealias Kind = AXWindowController.Kind

    @Test func aStandardWindowWithAMinimizeButtonThatCanBePressedIsAWindowOfItsOwn() {
        #expect(!WindowCatalog.isChildWindow(Kind(subrole: kAXStandardWindowSubrole, minimizeButton: .enabled)))
    }

    @Test func standardWindowsWithoutAMinimizeButtonStayChildren() {
        // Inspector windows have a close button only.
        #expect(WindowCatalog.isChildWindow(Kind(subrole: kAXStandardWindowSubrole, minimizeButton: .none)))
    }

    /// G-99: Finder's settings window is a standard window with a disabled minimize button (and zoom button).
    @Test func aSettingsWindowWithADisabledMinimizeButtonIsAChild() {
        #expect(WindowCatalog.isChildWindow(Kind(subrole: kAXStandardWindowSubrole, minimizeButton: .disabled)))
    }

    @Test func dialogsPanelsAndAlertsAreChildrenWhateverTheyHave() {
        for subrole in [kAXDialogSubrole, kAXSystemDialogSubrole, kAXFloatingWindowSubrole, kAXSystemFloatingWindowSubrole, "AXSheet"] {
            for button in [AXWindowController.MinimizeButton.none, .disabled, .enabled] {
                #expect(WindowCatalog.isChildWindow(Kind(subrole: subrole, minimizeButton: button)), "\(subrole) \(button)")
            }
        }
    }

    @Test func whatCannotBeReadKeepsTheOldBehaviour() {
        #expect(WindowCatalog.isChildWindow(nil))
        #expect(WindowCatalog.isChildWindow(Kind(subrole: nil, minimizeButton: .none)))
    }
}

/// G-99: what a session keeps about the windows it opens by itself.
struct AutoOpenBookTests {
    @Test func oneLookupPerWindowAtATime() {
        var book = AutoOpenBook()
        let r1 = book.reserve(7)
        #expect(r1)
        let r2 = book.reserve(7)
        #expect(!r2)
        let r3 = book.reserve(8)
        #expect(r3)
        book.release(7)
        let r4 = book.reserve(7)
        #expect(r4)
    }

    /// Review 09b174a..aab214b, Codex R4: a window's focus event that comes while its creation is looked up is not lost.
    @Test func aFocusEventDuringTheLookupOfACreationIsRemembered() {
        var book = AutoOpenBook()
        let created = book.reserve(7, trigger: .created)
        #expect(created)
        #expect(!book.tookFocusWhileLookedUp(7))
        // The same notification seen by another window's tracker is no focus.
        let seenAgain = book.reserve(7, trigger: .created)
        #expect(!seenAgain)
        #expect(!book.tookFocusWhileLookedUp(7))
        let focused = book.reserve(7, trigger: .focused)
        #expect(!focused)
        #expect(book.tookFocusWhileLookedUp(7))
        // A window made behind others without its focus stays without it.
        let behind = book.reserve(8, trigger: .created)
        #expect(behind)
        #expect(!book.tookFocusWhileLookedUp(8))
        book.release(7)
        #expect(!book.tookFocusWhileLookedUp(7))
        let again = book.reserve(7)
        #expect(again)
        #expect(!book.tookFocusWhileLookedUp(7))
        // With it the rule takes the window for one the operation brought up, as a focus event of its own would.
        let candidate = { (isFocused: Bool) in
            UserOpenedWindowRule.Candidate(trigger: .created, isWindowRole: true, isChildKind: false, reachesOutside: false,
                                           isTab: false, isFocused: isFocused, sinceOperation: 0.1, operationKind: .key,
                                           isDeclined: false, sincePreviousWindow: nil)
        }
        #expect(UserOpenedWindowRule.decide(candidate(false)) == .none)
        #expect(UserOpenedWindowRule.decide(candidate(true)) == .independent)
    }

    @Test func aDeclinedWindowIsRememberedUntilItIsShownAgain() {
        var book = AutoOpenBook()
        #expect(!book.isDeclined(7))
        book.decline(7)
        #expect(book.isDeclined(7))
        book.undecline(7)
        #expect(!book.isDeclined(7))
    }

    @Test func aWindowOfItsOwnIsAnnouncedOncePerOperation() {
        var book = AutoOpenBook()
        let r5 = book.shouldAnnounce(7, generation: 1)
        #expect(r5)
        let r6 = book.shouldAnnounce(7, generation: 1)
        #expect(!r6)
        let r7 = book.shouldAnnounce(7, generation: 2)
        #expect(r7)
        let r8 = book.shouldAnnounce(8, generation: 2)
        #expect(r8)
    }

    @Test func aWindowAtThePlaceOfOneThatLeftTheScreenIsATab() {
        let window = CGRect(x: 172, y: 192, width: 1241, height: 732)
        let hidden = AutoOpenBook.StreamedPlace(frame: window, isOnScreen: false)
        #expect(AutoOpenBook.samePlace(window.offsetBy(dx: 1, dy: -2), streamed: [hidden]) == .hiddenWindow)
        #expect(AutoOpenBook.samePlace(CGRect(x: 766, y: 258, width: 377, height: 392), streamed: [hidden]) == .none)
        #expect(AutoOpenBook.samePlace(window, streamed: []) == .none)
    }

    /// Finder put a ⌘N window exactly over a streamed window still on screen (2026-12-17): not a tab by itself.
    @Test func aWindowOverOneStillOnScreenIsNotATabYet() {
        let window = CGRect(x: 608, y: 203, width: 1241, height: 732)
        let shown = AutoOpenBook.StreamedPlace(frame: window, isOnScreen: true)
        let hidden = AutoOpenBook.StreamedPlace(frame: window, isOnScreen: false)
        let elsewhere = AutoOpenBook.StreamedPlace(frame: window.offsetBy(dx: -29, dy: -29), isOnScreen: false)
        #expect(AutoOpenBook.samePlace(window, streamed: [shown]) == .shownWindow)
        #expect(AutoOpenBook.samePlace(window, streamed: [shown, elsewhere]) == .shownWindow)
        #expect(AutoOpenBook.samePlace(window, streamed: [shown, hidden]) == .hiddenWindow)
    }
}

/// Which operation a window event may still owe its window to (review c31532d..09b174a, Codex R3).
struct UsableOperationTests {
    private let operation = OperationLedger.Operation(sessionID: UUID(), streamID: 10, topStreamID: 10, kind: .click,
                                                      time: 100, generation: 1)

    private func usable(since: TimeInterval?, previous: TimeInterval? = nil, withdrawn: Bool = false,
                        hasStream: Bool = true) -> Bool {
        AutoOpenBook.usableOperation(operation, sinceOperation: since, sincePreviousWindow: previous, isWithdrawn: withdrawn,
                                     hasStream: hasStream) != nil
    }

    @Test func aWindowWithinTheOperationsTimeBelongsToIt() {
        #expect(usable(since: 0.4))
        #expect(usable(since: UserOpenedWindowRule.operationWindow))
    }

    @Test func aWindowLongAfterTheOperationIsNotItsOwn() {
        // Windows A (0,0,500,400) and B (600,0,500,400) of one app are streamed; the last operation went to A 60 s ago,
        // and the app puts a dialog (650,50,220,120) inside B: it is B's, found by overlap, not a child of A.
        #expect(!usable(since: 60))
        let child = CGRect(x: 650, y: 50, width: 220, height: 120)
        let a = CGRect(x: 0, y: 0, width: 500, height: 400), b = CGRect(x: 600, y: 0, width: 500, height: 400)
        #expect(!ChildDialogRule.reachesOutside(child, owner: b))
        #expect(ChildDialogRule.reachesOutside(child, owner: a))
    }

    @Test func aWindowThatFollowsAnotherOfTheOperationStillBelongsToIt() {
        #expect(usable(since: 3.4, previous: 0.6))
        #expect(!usable(since: 3.4, previous: nil))
        #expect(!usable(since: UserOpenedWindowRule.longestChain + 0.1, previous: 0.2))
    }

    @Test func aWithdrawnOperationOrOneWhoseStreamEndedBringsNothingUp() {
        #expect(!usable(since: 0.2, withdrawn: true))
        #expect(!usable(since: 0.2, hasStream: false))
        #expect(!usable(since: nil))
    }
}

/// G-109: a streamed window being closed or minimized; the next window the app brings to the front is not the client's.
struct WindowPresenceTests {
    private func presence(after events: [WindowTrackerEvent]) -> Bool {
        var presence = WindowPresence()
        for event in events { presence.note(event) }
        return presence.hasLeftTheScreen
    }

    @Test func aWindowBeingClosedOrMinimizedHasLeft() {
        #expect(!presence(after: []))
        #expect(presence(after: [.closing]))
        #expect(presence(after: [.closing, .closed]))
        #expect(presence(after: [.minimized(true)]))
        // Things that happen meanwhile do not bring it back.
        #expect(presence(after: [.closing, .focused(false), .frame(.zero), .otherWindowFocused(7)]))
    }

    @Test func aNativeTabTakingItsPlaceOrTheWindowShownAgainIsBack() {
        #expect(!presence(after: [.closing, .retargeted(windowID: 8, frame: .zero, title: "b")]))
        #expect(!presence(after: [.minimized(true), .minimized(false)]))
    }
}

/// G-99: the latest operation on each app, shared by the sessions.
struct OperationLedgerTests {
    @Test func theLatestOperationOnAnAppWins() {
        let ledger = OperationLedger()
        let a = UUID(), b = UUID()
        ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .click, at: 5)
        ledger.record(processID: 10, sessionID: b, streamID: 4, topStreamID: 3, kind: .key, at: 6)
        let latest = ledger.latest(processID: 10)
        #expect(latest?.sessionID == b)
        #expect(latest?.topStreamID == 3)
        #expect(latest?.kind == .key)
        #expect(ledger.latest(processID: 11) == nil)
    }

    @Test func generationsTellOperationsApart() throws {
        let ledger = OperationLedger()
        let a = UUID()
        ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: 5)
        let first = try #require(ledger.latest(processID: 10)).generation
        ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: 6)
        #expect(try #require(ledger.latest(processID: 10)).generation > first)
    }

    @Test func anEndedStreamOrSessionBringsNothingUp() {
        let ledger = OperationLedger()
        let a = UUID(), b = UUID()
        ledger.record(processID: 10, sessionID: a, streamID: 2, topStreamID: 1, kind: .key, at: 5)
        ledger.record(processID: 11, sessionID: a, streamID: 5, topStreamID: 5, kind: .key, at: 5)
        ledger.record(processID: 12, sessionID: b, streamID: 1, topStreamID: 1, kind: .key, at: 5)
        // A dialog's stream ending keeps what went to it: the dialog's result comes up after it closed (G-110).
        ledger.forget(sessionID: a, streamID: 2)
        #expect(ledger.latest(processID: 10) != nil)
        ledger.forget(sessionID: a, streamID: 1)
        #expect(ledger.latest(processID: 10) == nil)
        #expect(ledger.latest(processID: 11) != nil)
        #expect(ledger.latest(processID: 12) != nil)
        ledger.forget(sessionID: a)
        #expect(ledger.latest(processID: 11) == nil)
        #expect(ledger.latest(processID: 12) != nil)
    }

    @Test func aKeyTypedAfterTheWindowCameUpDoesNotHideTheOneThatBroughtItUp() {
        // ⌘N at 10.00, the window's focus at 10.05, the next key at 10.10, looked up at 10.20.
        let ledger = OperationLedger()
        let a = UUID(), b = UUID()
        ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: 10.00)
        ledger.record(processID: 10, sessionID: b, streamID: 2, topStreamID: 2, kind: .key, at: 10.10)
        #expect(ledger.latest(processID: 10, atOrBefore: 10.05)?.sessionID == a)
        #expect(ledger.latest(processID: 10, atOrBefore: 9.99) == nil)
        #expect(ledger.latest(processID: 10)?.sessionID == b)
    }

    @Test func aWithdrawnOperationIsKnownToALookupThatCopiedIt() {
        let ledger = OperationLedger()
        let a = UUID()
        let failed = ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: 5)
        let other = ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: 6)
        ledger.withdraw(processID: 10, generation: failed)
        #expect(ledger.isWithdrawn(generation: failed))
        #expect(!ledger.isWithdrawn(generation: other))
        // Pushed out by many later ones: forgotten in the end.
        for generation in 1000..<(1000 + UInt64(OperationLedger.withdrawnKept)) { ledger.withdraw(processID: 11, generation: generation) }
        #expect(!ledger.isWithdrawn(generation: failed))
    }

    /// Codex R11: a menu item or an element action is recorded before it runs; a window waits for its outcome, and one
    /// that failed (also after the window's lookup copied it) brings nothing up.
    @Test func anOperationWithAnOutcomeIsUnsettledUntilItRan() {
        let ledger = OperationLedger()
        let a = UUID()
        let worked = ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: 5, isUnsettled: true)
        let failed = ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: 6, isUnsettled: true)
        let plain = ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: 7)
        #expect(ledger.isUnsettled(generation: worked))
        #expect(ledger.isUnsettled(generation: failed))
        #expect(!ledger.isUnsettled(generation: plain))
        ledger.settle(processID: 10, generation: worked, didWork: true)
        ledger.settle(processID: 10, generation: failed, didWork: false)
        #expect(!ledger.isUnsettled(generation: worked) && !ledger.isWithdrawn(generation: worked))
        #expect(!ledger.isUnsettled(generation: failed) && ledger.isWithdrawn(generation: failed))
        #expect(ledger.latest(processID: 10, atOrBefore: 6.5)?.generation == worked)
    }

    @Test func aLookupWaitsForATopLevelWindowWhenTheWindowTookTheFocus() {
        // Not on screen yet.
        #expect(AutoOpenBook.isNotReady(isFound: false, isTopLevel: false, trigger: .created, tookFocusWhileLookedUp: false))
        // Its focus notification, before it is among the app's windows in Accessibility (G-99).
        #expect(AutoOpenBook.isNotReady(isFound: true, isTopLevel: false, trigger: .focused, tookFocusWhileLookedUp: false))
        #expect(!AutoOpenBook.isNotReady(isFound: true, isTopLevel: true, trigger: .focused, tookFocusWhileLookedUp: false))
        // A window made that never took the focus and is no top-level window (a popup) is decided at once.
        #expect(!AutoOpenBook.isNotReady(isFound: true, isTopLevel: false, trigger: .created, tookFocusWhileLookedUp: false))
        // The focus came while the creation was looked up (its own lookup was not made): the creation's lookup waits
        // for it to be a top-level window (review aab214b..ccfcede, Codex R3).
        var book = AutoOpenBook()
        let reservedForCreation = book.reserve(7, trigger: .created)
        let reservedForFocus = book.reserve(7, trigger: .focused)
        #expect(reservedForCreation && !reservedForFocus)
        #expect(AutoOpenBook.isNotReady(isFound: true, isTopLevel: false, trigger: .created,
                                        tookFocusWhileLookedUp: book.tookFocusWhileLookedUp(7)))
        #expect(!AutoOpenBook.isNotReady(isFound: true, isTopLevel: true, trigger: .created,
                                         tookFocusWhileLookedUp: book.tookFocusWhileLookedUp(7)))
    }

    @Test func aLookupWaitsForTheOutcomeOnlyAWhile() {
        #expect(AutoOpenBook.waitsForOutcome(isUnsettled: true, sinceNotice: 0.2))
        #expect(!AutoOpenBook.waitsForOutcome(isUnsettled: true, sinceNotice: AutoOpenBook.unsettledWait))
        #expect(!AutoOpenBook.waitsForOutcome(isUnsettled: false, sinceNotice: 0))
    }

    @Test func operationsAreKeptForAWholeChainOfWindows() {
        #expect(OperationLedger.keptFor > UserOpenedWindowRule.longestChain + 1.5)
        let ledger = OperationLedger()
        let a = UUID()
        let first = ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: 0)
        // A key 5.5 s later does not push out the operation a window 5.8 s after it may still belong to (a chain).
        ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: 5.5)
        #expect(ledger.latest(processID: 10, atOrBefore: 0.5)?.generation == first)
    }

    @Test func aFailedOperationIsTakenBackWithoutTheOneAfterIt() {
        let ledger = OperationLedger()
        let a = UUID()
        let failed = ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: 5)
        let next = ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .click, at: 6)
        ledger.withdraw(processID: 10, generation: failed)
        #expect(ledger.latest(processID: 10)?.generation == next)
        #expect(ledger.latest(processID: 10, atOrBefore: 5.5) == nil)
        ledger.withdraw(processID: 10, generation: next)
        #expect(ledger.latest(processID: 10) == nil)
    }

    @Test func onlyTheRecentOperationsAreKept() {
        let ledger = OperationLedger()
        let a = UUID()
        for index in 0..<20 {
            ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: 100 + Double(index) * 0.01)
        }
        #expect(ledger.latest(processID: 10, atOrBefore: 100.05) == nil)
        // Past `keptFor` the old ones go.
        let later = 100.2 + OperationLedger.keptFor + 0.1
        ledger.record(processID: 10, sessionID: a, streamID: 1, topStreamID: 1, kind: .key, at: later)
        #expect(ledger.latest(processID: 10, atOrBefore: later - 0.5) == nil)
    }
}
