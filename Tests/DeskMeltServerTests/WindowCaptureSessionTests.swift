import CoreGraphics
import Testing

/// On-screen filter refresh guard: avoids replacing a stream's `SCContentFilter` with an empty window or app list while
/// the window is minimized, hidden or on another Space.
struct WindowCaptureSessionTests {
    @Test func displayStreamAlwaysAppliesRefresh() {
        #expect(WindowCaptureSession.filterRefreshDecision(
            isDisplay: true, isFocused: false, processID: 0, targetWindowID: 0, applicationPIDs: [], windowIDs: []
        ) == .apply)
    }

    @Test func focusedWindowAppliesWhenItsAppIsOnScreen() {
        #expect(WindowCaptureSession.filterRefreshDecision(
            isDisplay: false, isFocused: true, processID: 42, targetWindowID: 100, applicationPIDs: [10, 42, 99], windowIDs: []
        ) == .apply)
    }

    @Test func focusedWindowDefersWhenItsAppIsOffScreen() {
        #expect(WindowCaptureSession.filterRefreshDecision(
            isDisplay: false, isFocused: true, processID: 42, targetWindowID: 100, applicationPIDs: [10, 99], windowIDs: [100]
        ) == .deferUntilOnScreen)
    }

    @Test func unfocusedWindowAppliesWhenTargetWindowIsOnScreen() {
        #expect(WindowCaptureSession.filterRefreshDecision(
            isDisplay: false, isFocused: false, processID: 42, targetWindowID: 100, applicationPIDs: [42], windowIDs: [100, 101]
        ) == .apply)
    }

    @Test func unfocusedWindowDefersWhenTargetWindowIsOffScreenEvenIfAppHasOtherWindows() {
        #expect(WindowCaptureSession.filterRefreshDecision(
            isDisplay: false, isFocused: false, processID: 42, targetWindowID: 100, applicationPIDs: [42], windowIDs: [101]
        ) == .deferUntilOnScreen)
        #expect(WindowCaptureSession.filterRefreshDecision(
            isDisplay: false, isFocused: false, processID: 42, targetWindowID: 100, applicationPIDs: [], windowIDs: []
        ) == .deferUntilOnScreen)
    }

    // The order of lookups (`FilterRefreshState`, review of G-87).

    @Test func aWindowBackDuringALookupLooksAgainWhenThatLookupMissesIt() {
        var state = WindowCaptureSession.FilterRefreshState()
        let first = state.begin()
        // Restored while the lookup runs: nothing starts now, the running lookup is left to finish.
        let r1 = state.cameBack()
        #expect(!r1)
        let r2 = state.finish(first)
        #expect(r2)
        // Its list was taken while the window was off screen: look again at once.
        let r3 = state.deferUntilBack()
        #expect(r3)
        #expect(state.isPending)
        let second = state.begin()
        #expect(!state.isPending)
        let r4 = state.finish(second)
        #expect(r4)
    }

    @Test func aRefreshDeferredWhileOffScreenRunsWhenTheWindowIsBack() {
        var state = WindowCaptureSession.FilterRefreshState()
        let r5 = state.cameBack()
        #expect(!r5)
        let lookup = state.begin()
        let r6 = state.finish(lookup)
        #expect(r6)
        // Nothing came back meanwhile: wait.
        let r7 = state.deferUntilBack()
        #expect(!r7)
        let r8 = state.cameBack()
        #expect(r8)
    }

    @Test func anOlderOrStoppedLookupDoesNotCount() {
        var state = WindowCaptureSession.FilterRefreshState()
        let older = state.begin()
        let newer = state.begin()
        let r9 = state.finish(older)
        #expect(!r9)
        let r10 = state.finish(newer)
        #expect(r10)
        let r11 = state.finish(newer)
        #expect(!r11)
        let stopped = state.begin()
        state.stop()
        let r12 = state.finish(stopped)
        #expect(!r12)
        let r13 = state.cameBack()
        #expect(!r13)
    }
}

/// G-93: which of the app's other top-level windows a window's stream draws over it.
struct DrawsOverTargetTests {
    private typealias Kind = AXWindowController.Kind
    private let parent = CGRect(x: 102, y: 43, width: 877, height: 499)
    private let insideDialog = CGRect(x: 430, y: 174, width: 420, height: 132)
    private let dialog = Kind(subrole: "AXDialog", minimizeButton: .none)

    @Test func aDialogInsideTheWindowIsDrawnAtItsFirstAndLaterLayer() {
        #expect(WindowCaptureSession.drawsOverTarget(layer: 8, frame: insideDialog, kind: dialog, targetFrame: parent))
        #expect(WindowCaptureSession.drawsOverTarget(layer: 0, frame: insideDialog, kind: dialog, targetFrame: parent))
    }

    @Test func aDialogReachingOutsideIsLeftToItsChildStream() {
        let below = insideDialog.offsetBy(dx: 0, dy: 400)
        #expect(!WindowCaptureSession.drawsOverTarget(layer: 8, frame: below, kind: dialog, targetFrame: parent))
    }

    @Test func aStandardWindowInsideIsAWindowOfItsOwn() {
        let window = Kind(subrole: "AXStandardWindow", minimizeButton: .enabled)
        #expect(!WindowCaptureSession.drawsOverTarget(layer: 0, frame: insideDialog, kind: window, targetFrame: parent))
    }

    /// G-99: a settings window (disabled minimize button) inside the window is drawn in it, as a dialog is.
    @Test func aSettingsWindowInsideIsDrawn() {
        let settings = Kind(subrole: "AXStandardWindow", minimizeButton: .disabled)
        #expect(WindowCaptureSession.drawsOverTarget(layer: 0, frame: insideDialog, kind: settings, targetFrame: parent))
    }

    @Test func aWindowAboveTheAppLayersIsNotDrawn() {
        #expect(!WindowCaptureSession.drawsOverTarget(layer: 20, frame: insideDialog, kind: dialog, targetFrame: parent))
        #expect(!WindowCaptureSession.drawsOverTarget(layer: -1, frame: insideDialog, kind: dialog, targetFrame: parent))
    }

    /// Terminal reports some ordinary windows as `AXDialog` with a minimize button; `isChildWindow` counts them as
    /// children, so one inside the window is drawn too.
    @Test func aDialogWithAMinimizeButtonFollowsTheChildRule() {
        let kind = Kind(subrole: "AXDialog", minimizeButton: .enabled)
        #expect(WindowCaptureSession.drawsOverTarget(layer: 0, frame: insideDialog, kind: kind, targetFrame: parent))
    }
}

/// G-100: Finder on macOS 27 gives a window, while it changes from active to inactive, a small title-bar window just
/// in front of it (listed by Accessibility as a small window titled "Window"); capturing it brings the window it belongs
/// to along, so it goes with its own window, not the one it overlaps.
struct AttachedOwnersTests {
    typealias AppWindow = WindowCaptureSession.AppWindow
    let first = CGRect(x: 405, y: 288, width: 1241, height: 732)
    let second = CGRect(x: 434, y: 317, width: 1241, height: 732)

    @Test func aTitleBarWindowBelongsToTheWindowJustBehindIt() {
        let owners = WindowCaptureSession.attachedOwners(frontToBack: [
            AppWindow(id: 9161, frame: CGRect(x: 450, y: 333, width: 66, height: 20), isListed: true),
            AppWindow(id: 9160, frame: second, isListed: true, isOfItsOwn: true),
            AppWindow(id: 9156, frame: CGRect(x: 421, y: 304, width: 66, height: 20), isListed: false),
            AppWindow(id: 9112, frame: first, isListed: true, isOfItsOwn: true),
        ])
        #expect(owners == [9161: 9160, 9156: 9112])
    }

    @Test func aSheetSlidingOutOfTheTitleBarBelongsToItsWindow() {
        let sheet = CGRect(x: 600, y: 270, width: 500, height: 300)
        let owners = WindowCaptureSession.attachedOwners(frontToBack: [
            AppWindow(id: 77, frame: sheet, isListed: false),
            AppWindow(id: 9112, frame: first, isListed: true, isOfItsOwn: true),
            AppWindow(id: 9160, frame: second, isListed: true, isOfItsOwn: true),
        ])
        #expect(owners == [77: 9112])
    }

    @Test func aDialogInsideBelongsToTheWindowThatHoldsIt() {
        let dialog = CGRect(x: 700, y: 500, width: 400, height: 200)
        let owners = WindowCaptureSession.attachedOwners(frontToBack: [
            AppWindow(id: 80, frame: dialog, isListed: true),
            AppWindow(id: 9160, frame: second, isListed: true, isOfItsOwn: true),
            AppWindow(id: 9112, frame: first, isListed: true, isOfItsOwn: true),
        ])
        #expect(owners == [80: 9160])
    }

    @Test func aSmallDocumentWindowInsideAnotherIsNotAttached() {
        let owners = WindowCaptureSession.attachedOwners(frontToBack: [
            AppWindow(id: 81, frame: CGRect(x: 600, y: 400, width: 500, height: 300), isListed: true, isOfItsOwn: true),
            AppWindow(id: 9112, frame: first, isListed: true, isOfItsOwn: true),
        ])
        #expect(owners.isEmpty)
    }

    @Test func aWindowOfTheSameSizeOrWithNothingBehindItHasNoOwner() {
        let owners = WindowCaptureSession.attachedOwners(frontToBack: [
            AppWindow(id: 9344, frame: first, isListed: false),
            AppWindow(id: 9112, frame: first, isListed: true, isOfItsOwn: true),
            AppWindow(id: 5, frame: CGRect(x: 0, y: 0, width: 50, height: 50), isListed: false),
        ])
        #expect(owners.isEmpty)
    }

    @Test func titleBarButtonsOfADialogGoWithTheWindowTheDialogIsAttachedTo() {
        // T (title bar buttons) → D (a dialog inside document B) → B.
        let owners: [CGWindowID: CGWindowID] = [3: 2, 2: 1]
        #expect(WindowCaptureSession.rootOwner(of: 3, owners: owners, stoppingAt: [9]) == 1)
        // The chain stops at the stream's own window or one streamed by itself.
        #expect(WindowCaptureSession.rootOwner(of: 3, owners: owners, stoppingAt: [2]) == 2)
        #expect(WindowCaptureSession.rootOwner(of: 5, owners: owners, stoppingAt: []) == 5)
    }
}
