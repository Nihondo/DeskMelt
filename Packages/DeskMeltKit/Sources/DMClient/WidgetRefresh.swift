import DMProtocol
import Foundation

// parity: P-widget-refresh
/// When a connection asks for the widget list and pictures (G-102). While the widgets are shown and the connection is up,
/// the list is asked for once, then the pictures: every `interval` seconds for the overlay, once for the picker (its
/// candidates), never for a picker that shows only titles. A request waits for the answer to the previous one (or
/// `answerTimeout`); a list of more widgets than one request may name (`WidgetPictureRequest.mostWindowIDs`) is pictured
/// in several requests, one after the other. Closing or going to the background stops it. Losing the connection forgets
/// the list (a server numbers its lists from 1 on each connection) but not that the widgets are shown, so `connected`
/// lists them again. Pictures of an older list are dropped, and a newer list ends the wait for them; an answer that does
/// not name the windows asked for asks for the list again at once. A failed picture lets the round go on (the rest of a
/// long list is still asked for, F10) and asks for the list again at its end; when that list wants the same widgets,
/// their pictures wait for the interval, so a widget that keeps failing is not asked for back to back. The picker
/// takes a failed round again once per show, then keeps what it has.
/// Each `show` takes a new `token`, and `hide` ends only the show it names: a view that leaves the screen after another
/// has come (a sheet's dismissal) does not stop the newer one.
public struct WidgetRefresh: Equatable, Sendable {
    public static let interval = 2.0
    public static let answerTimeout = 10.0

    public enum Request: Equatable, Sendable {
        case list
        case pictures(generation: UInt32, windowIDs: [UInt32])
    }

    /// What the widgets on screen need.
    public enum Mode: String, Equatable, Sendable {
        /// The overlay: the chosen widgets' pictures, kept fresh.
        case overlay
        /// The picker with pictures: every widget pictured once (Codex R7: the plan's "once when it opens").
        case picker
        /// A picker that shows only the titles (Windows): the list alone.
        case titles
    }

    public private(set) var isShown = false
    public private(set) var mode = Mode.overlay
    /// The token of the latest `show`.
    public private(set) var token: UInt64 = 0
    /// Whether the connection is up (after the hello's answer) and the server offers widgets.
    public private(set) var isConnected = false
    /// The generation of the last list, nil before one came.
    public private(set) var generation: UInt32?
    /// The widgets to picture, from the last list.
    public private(set) var wanted: [UInt32] = []
    /// The windows of the pictures request on its way.
    public private(set) var asked: [UInt32] = []
    private var listAskedAt: Double?
    private var picturesAskedAt: Double?
    /// The list the pictures request on its way belongs to.
    private var askedGeneration: UInt32?
    /// The show the pictures request on its way was made for.
    private var askedToken: UInt64?
    private var lastPicturesAt: Double?
    /// Where in `wanted` the next request of this round starts (0: a new round).
    private var nextIndex = 0
    /// Every wanted widget of this list was pictured (what the picker needs).
    private var isRoundDone = false
    /// The list is asked for again because a picture was missing.
    private var listsAfterFailure = false
    /// A picture of this round was missing: the list is asked for again at the round's end.
    private var roundHadFailure = false
    /// How many failed rounds the picker of this show still takes again.
    private var pickerRetakesLeft = 0

    public init() {}

    /// The widgets come on screen, under a new `token`: the list is asked for again (it may have changed while hidden).
    public mutating func show(now: Double, mode: Mode = .overlay) -> Request? {
        isShown = true
        self.mode = mode
        token += 1
        listsAfterFailure = false
        isRoundDone = false
        nextIndex = 0
        roundHadFailure = false
        pickerRetakesLeft = 1
        return askList(now: now)
    }

    /// The widgets of the show `token` leave the screen; answers on their way still land. False when a later show has
    /// taken over, which goes on.
    @discardableResult
    public mutating func hide(token: UInt64) -> Bool {
        guard token == self.token else { return false }
        isShown = false
        return true
    }

    /// The connection was lost: the list and the requests on their way are forgotten, whether the widgets are shown is not.
    public mutating func disconnected() {
        isConnected = false
        generation = nil
        wanted = []
        asked = []
        listAskedAt = nil
        picturesAskedAt = nil
        askedGeneration = nil
        askedToken = nil
        lastPicturesAt = nil
        nextIndex = 0
        isRoundDone = false
        listsAfterFailure = false
        roundHadFailure = false
    }

    /// The connection is up (or back): widgets still shown are listed again.
    public mutating func connected(now: Double) -> Request? {
        isConnected = true
        return askList(now: now)
    }

    /// A list arrived; `wanted` are the widgets of it to picture (the chosen ones, or all of them for the picker).
    public mutating func listed(generation: UInt32, wanted: [UInt32], now: Double) -> Request? {
        listAskedAt = nil
        let wanted = mode == .titles ? [] : wanted
        let waits = listsAfterFailure && wanted == self.wanted
        listsAfterFailure = false
        // The pictures of an older list will be dropped: their answer is not waited for (Codex R6).
        if askedGeneration != generation {
            picturesAskedAt = nil
            asked = []
        }
        if wanted != self.wanted || generation != self.generation {
            nextIndex = 0
            isRoundDone = false
            roundHadFailure = false
        }
        self.generation = generation
        self.wanted = wanted
        return askPictures(now: now, waitsForInterval: waits)
    }

    /// Whether pictures answered for `generation` belong to the current list.
    public func accepts(generation: UInt32) -> Bool {
        self.generation == generation
    }

    /// Pictures arrived for `windowIDs` (in the answer's order); `allSucceeded` is false when one of them is missing. An
    /// answer to an older list is dropped and leaves the request of the current one waiting; an answer naming a newer
    /// list (one not received) or other windows than asked asks for the list again. The rest of a long list is asked
    /// for at once, also after a missing picture, which asks for the list again at the round's end.
    public mutating func pictured(generation: UInt32, windowIDs: [UInt32], allSucceeded: Bool, now: Double) -> Request? {
        if let current = self.generation, generation < current { return nil }
        let wasAsked = asked
        let wasAskedFor = askedToken
        picturesAskedAt = nil
        askedGeneration = nil
        askedToken = nil
        asked = []
        // The answer to a request of an earlier show: its pictures land, but this show's round and retakes are its own
        // (a failure there must not use up the picker's retake, review aab214b..ccfcede, Codex R2). This show asked for the
        // list, whose pictures come next; with the list already here, its round starts now.
        guard wasAskedFor == token else { return askPictures(now: now, waitsForInterval: false) }
        guard accepts(generation: generation), windowIDs == wasAsked else {
            // An answer of the current list naming other windows, not a newer list: its pictures then keep the interval.
            listsAfterFailure = accepts(generation: generation)
            nextIndex = 0
            roundHadFailure = false
            return askList(now: now)
        }
        guard wasAsked == chunk(at: nextIndex) else {
            // The wanted widgets changed while the request was on its way (another choice): a new round, at once.
            nextIndex = 0
            isRoundDone = false
            roundHadFailure = false
            return askPictures(now: now, waitsForInterval: false)
        }
        if !allSucceeded { roundHadFailure = true }
        nextIndex += wasAsked.count
        guard nextIndex >= wanted.count else { return askPictures(now: now, waitsForInterval: false) }
        nextIndex = 0
        guard roundHadFailure else {
            isRoundDone = true
            return nil
        }
        roundHadFailure = false
        if mode != .overlay {
            // The picker takes a failed round again once, then keeps what it has.
            guard pickerRetakesLeft > 0 else {
                isRoundDone = true
                return nil
            }
            pickerRetakesLeft -= 1
        }
        // A missing picture of the current list: the list again, whose pictures then keep the interval.
        listsAfterFailure = true
        return askList(now: now)
    }

    /// Called about every half second while shown.
    public mutating func tick(now: Double) -> Request? {
        guard isShown, isConnected else { return nil }
        if let asked = listAskedAt {
            guard now - asked >= Self.answerTimeout else { return nil }
            listAskedAt = nil
            return askList(now: now)
        }
        return askPictures(now: now, waitsForInterval: true)
    }

    private mutating func askList(now: Double) -> Request? {
        guard isShown, isConnected else { return nil }
        if let asked = listAskedAt, now - asked < Self.answerTimeout { return nil }
        listAskedAt = now
        return .list
    }

    private mutating func askPictures(now: Double, waitsForInterval: Bool) -> Request? {
        guard isShown, listAskedAt == nil, let generation, !wanted.isEmpty else { return nil }
        if let asked = picturesAskedAt, now - asked < Self.answerTimeout { return nil }
        // The picker's candidates are pictured once; the overlay's again after the interval.
        if mode != .overlay, isRoundDone { return nil }
        if nextIndex == 0 {
            if waitsForInterval, let last = lastPicturesAt, now - last < Self.interval { return nil }
            lastPicturesAt = now
        }
        let windowIDs = chunk(at: nextIndex)
        picturesAskedAt = now
        askedGeneration = generation
        askedToken = token
        asked = windowIDs
        return .pictures(generation: generation, windowIDs: windowIDs)
    }

    /// The wanted widgets one request starting at `index` names.
    private func chunk(at index: Int) -> [UInt32] {
        guard index < wanted.count else { return [] }
        return Array(wanted[index..<min(wanted.count, index + WidgetPictureRequest.mostWindowIDs)])
    }
}
