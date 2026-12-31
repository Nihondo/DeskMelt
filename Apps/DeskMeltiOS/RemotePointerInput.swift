import DMClient
import DMInput
import os
import UIKit

#if DEBUG
@MainActor
private final class ProbeLongPress: UILongPressGestureRecognizer {
    var probeState: UIGestureRecognizer.State = .possible
    var probeLocation = CGPoint(x: 100, y: 100)
    override var state: UIGestureRecognizer.State {
        get { probeState }
        set { probeState = newValue }
    }
    override func location(in view: UIView?) -> CGPoint { probeLocation }
}

@MainActor
private final class TouchModeProbePan: UIPanGestureRecognizer {
    var probeState: UIGestureRecognizer.State = .possible
    override var state: UIGestureRecognizer.State {
        get { probeState }
        set { probeState = newValue }
    }
    override func location(in view: UIView?) -> CGPoint { CGPoint(x: 100, y: 100) }
    override func translation(in view: UIView?) -> CGPoint { CGPoint(x: 0, y: 20) }
    override func velocity(in view: UIView?) -> CGPoint { CGPoint(x: 0, y: 1200) }
}
#endif

/// Turns touches, the iPad pointer and its scrolling on a canvas into the remote window's mouse input. Fingers follow
/// the touch mode: touch (the finger points where it is: a tap clicks, one finger scrolls, a long press is a right click
/// when the finger lifts where it was and a drag when it moves on) or trackpad (the screen moves a cursor). The pointer
/// of a trackpad or mouse always works where it is.
@MainActor
final class RemotePointerInput: NSObject, UIGestureRecognizerDelegate, UIPointerInteractionDelegate {
    /// After a tap, a finger that goes down this soon holds the button down when it drags (trackpad mode), as with tap to
    /// click on a Mac. Counted until the finger touches, not until it has moved far enough to be a drag: that took a
    /// good part of the time, and 0.35 s measured to the drag felt too short.
    private static let tapDragInterval: TimeInterval = 0.5
    /// How far a finger moves after a long press before it drags instead of right-clicking, in points. Wide enough that
    /// the finger shifting a little while it waits does not turn a right click into a drag.
    private static let longPressDragDistance: CGFloat = 16
    /// A tap that ends this soon after a finger stopped a glide is not a click.
    private static let glideStopTapInterval: TimeInterval = 0.4
    /// The most one step of scrolling at the edge covers (seconds), whatever the time between two frames.
    private static let longestEdgeScrollStep: CFTimeInterval = 0.1
    static let directTouches = [NSNumber(value: UITouch.TouchType.direct.rawValue)]
    static let pointerTouches = [NSNumber(value: UITouch.TouchType.indirectPointer.rawValue)]

    var touchMode: TouchMode = .oneFingerScroll {
        willSet {
            if newValue != touchMode { cancelTouchInteraction() }
        }
        didSet {
            guard touchMode != oldValue else { return }
            remotePointer = nil
            cursor = VirtualCursor()
            updateCursor()
        }
    }
    /// How long a finger rests before it is a long press; the ring around it (`PointerFeedbackView`) fills up in this time.
    /// A setting (`ClientSettings.longPressDuration`, I-36): 0.5 s fired by mistake for the user and 0.8 s was too slow
    /// (2026-11-18), so the length is theirs to choose.
    var longPressDuration: TimeInterval = ClientSettings.defaultLongPressDuration {
        didSet {
            longPress.minimumPressDuration = longPressDuration
            pad?.longPress.minimumPressDuration = longPressDuration
        }
    }
    var onInput: ((InputEvent) -> Void)?
    /// Trackpad mode: a click of the cursor the window takes itself (a Windows window's close button in the video follows
    /// the Close Button setting, review R4); true when it did, and nothing is sent.
    var takesClick: ((NormalizedPoint) -> Bool)?
    /// Trackpad mode, on a window with dialogs floating over it: the dialogs' inputs, the topmost last. The dialogs take no
    /// touches in this mode, so the window's one cursor goes over them: it is drawn in the dialog it is over, and what it
    /// does there goes to that dialog (A-65 / I-60).
    var overlays: (() -> [RemotePointerInput])?
    /// Trackpad mode: more places for the cursor, in shares of the video (`RemoteCanvasView.neighborAreas`).
    var neighborAreas: (() -> [CGRect])?
    /// The window's picture is not seen ("Controls Only"): the cursor and a scroll go as far as this says, not by the picture's scale.
    var remotePointsPerFingerPoint: (() -> Double?)?
    /// Touch mode: where another client's pointer is over this window (G-118); drawn until this device points here itself.
    var remotePointer: NormalizedPoint? {
        didSet { if remotePointer != oldValue { updateCursor() } }
    }
    /// A dialog's input (`overlays` of its window): in trackpad mode it draws only the cursor its window lends it.
    var isOverlay = false {
        didSet { updateCursor() }
    }
    /// Trackpad mode (I-35): whether the view scrolls by itself while the cursor is near the edge of the visible area.
    var isEdgeScrollEnabled = true {
        didSet {
            if !isEdgeScrollEnabled { stopEdgeScroll() }
        }
    }
    /// The speed (canvas points per second) at which the view should scroll with the cursor at a position; zero when
    /// it should not.
    var edgeScrollVelocity: ((NormalizedPoint) -> CGVector)?
    /// A cursor position brought back into the visible area: a cursor the user cannot see would be scrolled along
    /// with the view to the end of the video.
    var clampedToVisibleArea: ((NormalizedPoint) -> NormalizedPoint)?
    /// Scrolls the view by canvas points and tells how far the video moved as a share of its size, which is how far
    /// the cursor has to go for it to stay where it is on the screen.
    var scrollViewForEdge: ((CGPoint) -> CGVector)?
    /// Where the pointer is, or where the last click or drag went: what is being typed into is usually near it.
    var focusPosition: NormalizedPoint? {
        hoverPosition ?? (touchMode == .trackpad ? (isOverlay ? lentCursorPosition : cursor.position) : lastPosition)
    }
    /// Modifiers held on the keyboard below the fold, besides those of a hardware keyboard.
    var softModifiers: (() -> UInt64)?
    /// Any touch or click; the window becomes the one input goes to.
    var onTouch: (() -> Void)?
    /// Whether a point of the canvas is on the map of the video, which takes the touches there.
    var isOverNavigator: ((CGPoint) -> Bool)?
    /// The remote window's size in its own points; fingers are turned into movement of its content with it.
    var remoteSize: CGSize = .zero
    /// The canvas's two-finger pan, which may be recognized together with the one-finger drag (trackpad mode).
    weak var twoFingerPan: UIPanGestureRecognizer?
    /// The canvas's pinch, ended when three fingers take over.
    weak var pinch: UIPinchGestureRecognizer?
    /// Three fingers swiped up (G-102): the server's widgets come over the stage.
    var onThreeFingerSwipeUp: (() -> Void)?

    /// The ring that shows when a touch changes what it does (long press, drag); set by the canvas.
    weak var feedback: PointerFeedbackView?

    private unowned let canvas: UIView
    private unowned let videoView: RemoteVideoView
    private let longPress = UILongPressGestureRecognizer()
    private let fingerDrag = UIPanGestureRecognizer()
    /// Sees every finger going down, before any other gesture is recognized: that is what stops a glide.
    private let touchDown = UILongPressGestureRecognizer()
    private var touchRecognizers: [UIGestureRecognizer] = []
    /// Three fingers, in either touch mode. Once it begins, what the fingers were doing ends and nothing more goes to the
    /// remote window until every finger is up (the pan ends only then).
    private let threeFingerPan = UIPanGestureRecognizer()
    private var isWaitingForFingersUp = false
    /// The same finger gestures on a trackpad of its own below the fold (`attach(trackpad:)`), while there is one.
    private var pad: Pad?
    /// When a finger going down stopped a glide. The tap that finishes that touch only stopped it: it is not a click.
    private var glideStoppedTime: TimeInterval = -.infinity
    private var clicks = ClickSequence()
    private var cursor = VirtualCursor()
    /// Trackpad mode: the dialog the cursor is over (`overlays`), which draws it.
    private weak var cursorOverlay: RemotePointerInput?
    /// A dialog: where its window's cursor is over it (`overlays`).
    private var lentCursorPosition: NormalizedPoint?
    /// While a button is held: the dialog it was pressed on, so that the drag and the release go there too, or nil for
    /// this window (`isButtonPressed`).
    private weak var pressedOverlay: RemotePointerInput?
    /// Whether the held button was pressed on a dialog: when that dialog goes during the drag, the rest of the drag
    /// goes nowhere rather than to this window (agy R24).
    private var isPressedOnOverlay = false
    private var isButtonPressed = false
    /// Where the pointer is while it is over the video.
    private var hoverPosition: NormalizedPoint?
    private var lastTapTime: TimeInterval = -.infinity
    /// When a finger last went down (any mode), for the tap-then-drag of the trackpad mode.
    private var lastTouchDownTime: TimeInterval = -.infinity
    /// Trackpad mode: whether the current one-finger drag holds the button (tap, then drag).
    private var isHoldingButton = false
    /// Touch mode: where the current long press began (in the video view), and whether it has become a drag.
    private var longPressStart: CGPoint?
    /// Trackpad mode: where the current long press began, in the canvas (the finger moves the cursor, it does not point).
    private var longPressCanvasStart: CGPoint?
    private var isLongPressDragging = false
    /// Where the last click, drag or pointer move went.
    private var lastPosition: NormalizedPoint?
    private var lastTranslation = CGPoint.zero
    private var scrollPosition = NormalizedPoint(x: 0.5, y: 0.5)
    private var scrollRemainder = CGPoint.zero
    /// Kept until a matching touch-scroll end, including when a mode change cancels recognition.
    private var activeTouchScrollModifiers: UInt64?
    /// The glide after the fingers lifted, sent as momentum events by a display link.
    private var momentum: ScrollMomentum?
    private var momentumLink: CADisplayLink?
    private var momentumTime: CFTimeInterval = 0
    private var momentumRemainder = CGPoint.zero
    private var momentumModifiers: UInt64 = 0
    private var isMomentumStarted = false
    /// The scrolling of the view while the cursor rests at its edge (I-35), driven by a display link.
    private var edgeScrollLink: CADisplayLink?
    private var edgeScrollTime: CFTimeInterval = 0
    private var edgeScrollModifiers: UInt64 = 0
    #if DEBUG
    private var scrollTrace = ScrollTrace()
    #endif

    init(canvas: UIView, videoView: RemoteVideoView) {
        self.canvas = canvas
        self.videoView = videoView
        super.init()
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))
        let twoFingerTap = UITapGestureRecognizer(target: self, action: #selector(twoFingerTapped(_:)))
        twoFingerTap.numberOfTouchesRequired = 2
        longPress.addTarget(self, action: #selector(longPressed(_:)))
        longPress.minimumPressDuration = longPressDuration
        // A tap is a click only once it is clear it is not a long press (which fails as soon as the finger lifts).
        tap.require(toFail: longPress)
        fingerDrag.addTarget(self, action: #selector(dragged(_:)))
        fingerDrag.maximumNumberOfTouches = 1
        for recognizer in [tap, twoFingerTap, longPress, fingerDrag] as [UIGestureRecognizer] {
            recognizer.allowedTouchTypes = Self.directTouches
        }

        touchDown.addTarget(self, action: #selector(touchedDown(_:)))
        touchDown.minimumPressDuration = 0
        touchDown.allowableMovement = .greatestFiniteMagnitude
        touchDown.cancelsTouchesInView = false
        touchDown.allowedTouchTypes = Self.directTouches

        let click = UITapGestureRecognizer(target: self, action: #selector(pointerClicked(_:)))
        let secondaryClick = UITapGestureRecognizer(target: self, action: #selector(secondaryClicked(_:)))
        secondaryClick.buttonMaskRequired = .secondary
        let pointerDrag = UIPanGestureRecognizer(target: self, action: #selector(pointerDragged(_:)))
        for recognizer in [click, secondaryClick, pointerDrag] as [UIGestureRecognizer] {
            recognizer.allowedTouchTypes = Self.pointerTouches
        }
        // Trackpad and mouse wheel scrolling; no touches.
        let scroll = UIPanGestureRecognizer(target: self, action: #selector(scrolled(_:)))
        scroll.allowedScrollTypesMask = .all
        scroll.allowedTouchTypes = []
        let hover = UIHoverGestureRecognizer(target: self, action: #selector(hovered(_:)))

        threeFingerPan.addTarget(self, action: #selector(threeFingersPanned(_:)))
        threeFingerPan.minimumNumberOfTouches = 3
        threeFingerPan.maximumNumberOfTouches = 3
        threeFingerPan.allowedTouchTypes = Self.directTouches

        for recognizer in [tap, twoFingerTap, longPress, fingerDrag, touchDown, click, secondaryClick, pointerDrag, scroll, hover,
                           threeFingerPan] as [UIGestureRecognizer] {
            recognizer.delegate = self
            canvas.addGestureRecognizer(recognizer)
        }
        touchRecognizers = [tap, twoFingerTap, longPress, fingerDrag, touchDown]
        // The remote cursor is drawn instead (`RemoteVideoView.setCursorPosition`).
        canvas.addInteraction(UIPointerInteraction(delegate: self))
    }

    /// The mouse button held beside the trackpad below the fold: a finger that moves the cursor meanwhile drags with it.
    private var padButton: MouseButton?
    private var padClickCount = 1
    /// A button beside the trackpad was held during this long press: the finger only moves the cursor until it lifts, also once
    /// the button is let go.
    private var longPressOnlyMoves = false

    /// The button the cursor drags with, if any.
    private var draggingButton: MouseButton? { padButton ?? (isHoldingButton ? .left : nil) }

    /// A button beside the trackpad went down, for as long as a finger is on it; one at a time, as the trackpad's own drags.
    func pressPadButton(_ button: MouseButton) {
        guard pad != nil, padButton == nil, !isHoldingButton else { return }
        touched()
        lastTapTime = -.infinity
        if button == .left, isClickTaken(at: cursor.position) { return }
        padButton = button
        if longPressCanvasStart != nil {
            longPressOnlyMoves = true
            lastTranslation = .zero
        }
        padClickCount = button == .left
            ? clicks.click(at: videoView.point(for: cursor.position), time: ProcessInfo.processInfo.systemUptime) : 1
        lastPosition = cursor.position
        send(.mouseMove(position: cursor.position, modifiers: softModifiers?() ?? 0))
        send(.mouseDown(button: button, position: cursor.position, clickCount: padClickCount, modifiers: softModifiers?() ?? 0))
    }

    func releasePadButton(_ button: MouseButton) {
        guard padButton == button else { return }
        padButton = nil
        send(.mouseUp(button: button, position: cursor.position, clickCount: padClickCount, modifiers: softModifiers?() ?? 0))
    }

    /// The wheel beside the trackpad turned by whole notches (positive is up).
    func turnPadWheel(notches: Int) {
        guard pad != nil, notches != 0 else { return }
        touched()
        let action: KeyPaletteMouseAction = notches > 0 ? .wheelUp : .wheelDown
        for _ in 0..<abs(notches) { action.events(at: cursor.position, modifiers: softModifiers?() ?? 0).forEach(send) }
    }

    /// The recognizers on a trackpad below the fold.
    private struct Pad {
        weak var view: UIView?
        let touchDown: UILongPressGestureRecognizer
        let longPress: UILongPressGestureRecognizer
        let fingerDrag: UIPanGestureRecognizer
        let twoFingerPan: UIPanGestureRecognizer
        let threeFingerPan: UIPanGestureRecognizer
        /// Those that are ended when the mode changes or three fingers take over (`touchRecognizers`).
        let touchRecognizers: [UIGestureRecognizer]
        var all: [UIGestureRecognizer] { touchRecognizers + [twoFingerPan, threeFingerPan] }
    }

    /// Fingers on `view` move this window's cursor, as on the canvas in trackpad mode (which must be the touch mode while it is
    /// attached): the gestures and what they do are the canvas's, only the place they are made on is another.
    func attach(trackpad view: UIView) {
        guard pad?.view !== view else { return }
        detachTrackpad()
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))
        let twoFingerTap = UITapGestureRecognizer(target: self, action: #selector(twoFingerTapped(_:)))
        twoFingerTap.numberOfTouchesRequired = 2
        let longPress = UILongPressGestureRecognizer(target: self, action: #selector(longPressed(_:)))
        longPress.minimumPressDuration = longPressDuration
        tap.require(toFail: longPress)
        let fingerDrag = UIPanGestureRecognizer(target: self, action: #selector(dragged(_:)))
        fingerDrag.maximumNumberOfTouches = 1
        let touchDown = UILongPressGestureRecognizer(target: self, action: #selector(touchedDown(_:)))
        touchDown.minimumPressDuration = 0
        touchDown.allowableMovement = .greatestFiniteMagnitude
        touchDown.cancelsTouchesInView = false
        let twoFingerPan = UIPanGestureRecognizer(target: self, action: #selector(padScrolled(_:)))
        twoFingerPan.minimumNumberOfTouches = 2
        twoFingerPan.maximumNumberOfTouches = 2
        let threeFingerPan = UIPanGestureRecognizer(target: self, action: #selector(threeFingersPanned(_:)))
        threeFingerPan.minimumNumberOfTouches = 3
        threeFingerPan.maximumNumberOfTouches = 3
        let pad = Pad(view: view, touchDown: touchDown, longPress: longPress, fingerDrag: fingerDrag, twoFingerPan: twoFingerPan,
                      threeFingerPan: threeFingerPan, touchRecognizers: [tap, twoFingerTap, longPress, fingerDrag, touchDown])
        for recognizer in pad.all {
            recognizer.allowedTouchTypes = Self.directTouches
            recognizer.delegate = self
            view.addGestureRecognizer(recognizer)
        }
        self.pad = pad
    }

    /// `view` goes (the panel changed, the stage is unfolded, another window is shown). Nothing happens when another trackpad has
    /// taken its place.
    func detach(trackpad view: UIView) {
        if pad?.view === view { detachTrackpad() }
    }

    /// What the trackpad was doing ends.
    private func detachTrackpad() {
        guard let pad else { return }
        cancelTouchInteraction()
        isWaitingForFingersUp = false
        pad.all.forEach { $0.view?.removeGestureRecognizer($0) }
        self.pad = nil
    }

    @objc private func padScrolled(_ recognizer: UIPanGestureRecognizer) { scroll(recognizer, isTouch: true) }

    /// Three fingers came down: the one-, two-finger and pinch gestures end once (a scroll gets its end), and nothing goes to
    /// the remote window until every finger is up. An upward swipe shows the widgets.
    @objc private func threeFingersPanned(_ recognizer: UIPanGestureRecognizer) {
        switch recognizer.state {
        case .began:
            cancelTouchInteraction()
            if let pinch, pinch.isEnabled {
                pinch.isEnabled = false
                pinch.isEnabled = true
            }
            isWaitingForFingersUp = true
        case .ended:
            isWaitingForFingersUp = false
            let moved = recognizer.translation(in: canvas)
            if moved.y < -60, abs(moved.y) > abs(moved.x) { onThreeFingerSwipeUp?() }
        case .cancelled, .failed:
            isWaitingForFingersUp = false
        default:
            break
        }
    }

    /// Two fingers touched to move the view: a gliding scroll stops, and the window becomes the one input goes to.
    func noteViewTouch() {
        touched()
        feedback?.cancelProgress()
    }

    /// A second finger came, or the view is being pinched: the finger resting is not going to be a long press.
    func cancelFeedbackProgress() { feedback?.cancelProgress() }

    /// Any touch or click: a gliding scroll stops, and the window becomes the one input goes to.
    private func touched() {
        remotePointer = nil
        stopMomentum()
        stopEdgeScroll()
        // Trackpad mode: the dialog the cursor is over becomes the window input goes to.
        (cursorOverlay?.onTouch ?? onTouch)?()
    }

    /// Cancel using the old mode, so every held button/scroll receives its matching end before the new mode starts.
    private func cancelTouchInteraction() {
        for recognizer in touchRecognizers + (pad?.touchRecognizers ?? []) + [twoFingerPan, pad?.twoFingerPan].compactMap({ $0 }) where recognizer.isEnabled {
            recognizer.isEnabled = false
            recognizer.isEnabled = true
        }
        if let padButton { releasePadButton(padButton) }
        if isHoldingButton || isLongPressDragging {
            releaseButton(at: lastPosition ?? NormalizedPoint(x: 0.5, y: 0.5), modifiers: modifiers(fingerDrag))
        }
        isHoldingButton = false
        isLongPressDragging = false
        longPressStart = nil
        longPressCanvasStart = nil
        feedback?.reset()
        if let modifiers = activeTouchScrollModifiers {
            activeTouchScrollModifiers = nil
            sendScroll(dx: 0, dy: 0, phase: 4, momentumPhase: 0, modifiers: modifiers)
        }
        lastTapTime = -.infinity
        clicks = ClickSequence()
        stopMomentum()
        stopEdgeScroll()
    }

    #if DEBUG
    /// Exercises the UIKit adapter in the isolated demo, including a running display-link glide.
    static func runTouchModeChangeProbe() async -> Bool {
        let canvas = UIView(frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        let video = RemoteVideoView()
        video.frame = canvas.bounds
        canvas.addSubview(video)
        defer { withExtendedLifetime((canvas, video)) {} }
        let input = RemotePointerInput(canvas: canvas, videoView: video)
        var events: [InputEvent] = []
        var releaseModes: [TouchMode] = []
        input.onInput = { [weak input] event in
            events.append(event)
            if case .mouseUp = event, let input { releaseModes.append(input.touchMode) }
        }
        let pan = TouchModeProbePan()
        canvas.addGestureRecognizer(pan)
        // A tap, then a drag in the trackpad mode holds the button; leaving the mode releases it in the old mode.
        input.touchMode = .trackpad
        input.lastTapTime = ProcessInfo.processInfo.systemUptime
        pan.probeState = .began
        input.moveCursor(pan)
        pan.probeState = .changed
        input.moveCursor(pan)
        input.touchMode = .oneFingerScroll
        let downs = events.filter { if case .mouseDown = $0 { true } else { false } }.count
        let ups = events.filter { if case .mouseUp = $0 { true } else { false } }.count
        guard downs == 1, ups == 1, releaseModes == [.trackpad], !input.isHoldingButton else { return false }

        events.removeAll()
        pan.probeState = .began
        input.scroll(pan, isTouch: true)
        input.touchMode = .trackpad
        guard case .scroll(let end)? = events.last, end.scrollPhase == 4,
              input.activeTouchScrollModifiers == nil else { return false }
        events.removeAll()
        input.touchMode = .oneFingerScroll
        pan.probeState = .began
        input.scroll(pan, isTouch: true)
        pan.probeState = .ended
        input.scroll(pan, isTouch: true)
        // Await an actual display-link tick; changing the mode then must send momentum end and invalidate the link.
        for _ in 0..<60 {
            if input.isMomentumStarted { break }
            try? await Task.sleep(for: .milliseconds(16))
        }
        guard input.isMomentumStarted else { return false }
        input.touchMode = .trackpad
        let count = events.count
        guard case .scroll(let last)? = events.last, last.momentumPhase == 3, input.momentumLink == nil else { return false }
        try? await Task.sleep(for: .milliseconds(100))
        return events.count == count && !input.isHoldingButton
    }

    /// Exercises the ring that shows what a touch is turning into (long press, drag) with the real handlers and fake
    /// recognizers in the isolated demo: the phases it goes through and the mouse input that goes with them.
    static func runFeedbackProbe() async -> Bool {
        let canvas = RemoteCanvasView(sizeMode: .fit)
        canvas.frame = CGRect(x: 0, y: 0, width: 400, height: 300)
        let remote = CGSize(width: 400, height: 300)
        canvas.videoView.videoAspectSize = remote
        canvas.remoteSize = remote
        canvas.layoutIfNeeded()
        defer { withExtendedLifetime(canvas) {} }
        var events: [InputEvent] = []
        canvas.onInput = { events.append($0) }
        let input = canvas.probePointerInput
        let pan = TouchModeProbePan()
        let down = ProbeLongPress()
        let press = ProbeLongPress()
        func phase() -> PointerFeedbackState.Phase { input.feedback?.state.phase ?? .idle }
        func count(_ matches: (InputEvent) -> Bool) -> Int { events.filter(matches).count }
        func clicks(_ button: MouseButton) -> Int {
            count { if case .mouseDown(let down, _, _, _) = $0 { down == button } else { false } }
        }
        func fingerDown() {
            down.probeState = .began
            input.touchedDown(down)
        }
        func fingerUp() {
            down.probeState = .ended
            input.touchedDown(down)
        }
        func longPress(_ state: UIGestureRecognizer.State, at point: CGPoint = CGPoint(x: 100, y: 100)) {
            press.probeState = state
            press.probeLocation = point
            input.longPressed(press)
        }
        func reset() {
            input.touchMode = .trackpad
            input.touchMode = .oneFingerScroll
            events.removeAll()
        }

        // 1. Touch mode: resting becomes a long press, moving on drags, lifting ends it.
        reset()
        fingerDown()
        guard phase() == .progressing else { return false }
        longPress(.began)
        guard phase() == .armed else { return false }
        longPress(.changed, at: CGPoint(x: 130, y: 100))
        guard phase() == .dragging, clicks(.left) == 1 else { return false }
        longPress(.ended, at: CGPoint(x: 130, y: 100))
        fingerUp()
        guard phase() == .idle, count({ if case .mouseUp = $0 { true } else { false } }) == 1 else { return false }

        // 2. A long press lifted in place right-clicks.
        reset()
        fingerDown()
        longPress(.began)
        longPress(.ended)
        fingerUp()
        guard phase() == .idle, clicks(.right) == 1, clicks(.left) == 0 else { return false }

        // 3. A finger that moves on to scroll is not a long press.
        reset()
        fingerDown()
        guard phase() == .progressing else { return false }
        pan.probeState = .began
        input.scroll(pan, isTouch: true)
        guard phase() == .idle else { return false }
        pan.probeState = .ended
        input.scroll(pan, isTouch: true)
        fingerUp()

        // 4. A finger that lifts before the long press never shows the ring for long.
        reset()
        fingerDown()
        fingerUp()
        guard phase() == .idle else { return false }

        // 5. Trackpad: a tap, then a drag holds the button, and the ring says so.
        reset()
        input.touchMode = .trackpad
        input.lastTapTime = ProcessInfo.processInfo.systemUptime
        fingerDown()
        pan.probeState = .began
        input.moveCursor(pan)
        guard phase() == .dragging else { return false }
        pan.probeState = .ended
        input.moveCursor(pan)
        fingerUp()
        guard phase() == .idle else { return false }

        // 6. Trackpad: a long press, then a move, drags with the cursor.
        reset()
        input.touchMode = .trackpad
        fingerDown()
        longPress(.began)
        guard phase() == .armed else { return false }
        longPress(.changed, at: CGPoint(x: 130, y: 100))
        guard phase() == .dragging, clicks(.left) == 1 else { return false }
        longPress(.ended, at: CGPoint(x: 130, y: 100))
        fingerUp()
        guard phase() == .idle else { return false }

        // 7. Changing the mode drops the ring.
        reset()
        fingerDown()
        longPress(.began)
        input.touchMode = .trackpad
        return phase() == .idle
    }

    /// Exercises the scrolling at the edge (I-35) with a real zoomed-in canvas in the isolated demo, display link included.
    static func runEdgeScrollProbe() async -> Bool {
        let canvas = RemoteCanvasView(sizeMode: .keep)
        canvas.frame = CGRect(x: 0, y: 0, width: 400, height: 300)
        let remote = CGSize(width: 1400, height: 1000)
        canvas.videoView.videoAspectSize = remote
        canvas.remoteSize = remote
        canvas.layoutIfNeeded()
        defer { withExtendedLifetime(canvas) {} }
        var events: [InputEvent] = []
        canvas.onInput = { events.append($0) }
        let input = canvas.probePointerInput
        let pan = TouchModeProbePan()

        func count(_ matches: (InputEvent) -> Bool) -> Int { events.filter(matches).count }
        func moves() -> Int { count { if case .mouseMove = $0 { true } else { false } } }
        func drags() -> Int { count { if case .mouseDrag = $0 { true } else { false } } }
        func cursorPoint() -> CGPoint? {
            canvas.pointerPosition.map { canvas.videoView.convert(canvas.videoView.point(for: $0), to: canvas) }
        }
        func isNear(_ a: CGPoint?, _ b: CGPoint) -> Bool { a.map { abs($0.x - b.x) < 1 && abs($0.y - b.y) < 1 } ?? false }
        func wait(seconds: Double = 2, until condition: () -> Bool) async -> Bool {
            var remaining = Int(seconds * 60)
            while remaining > 0, !condition() {
                try? await Task.sleep(for: .milliseconds(16))
                remaining -= 1
            }
            return condition()
        }
        /// Zoomed in with the top left of the video in sight and the cursor back in the middle of the video (off screen).
        func reset() {
            canvas.probeShowTopLeft(zoom: 1)
            input.touchMode = .oneFingerScroll
            input.touchMode = .trackpad
            events.removeAll()
        }
        /// A finger that moves down a little: the cursor goes to the bottom right corner of what is visible.
        func drag(holdsButton: Bool = false) {
            pan.probeState = .began
            if holdsButton { input.lastTapTime = ProcessInfo.processInfo.systemUptime }
            input.moveCursor(pan)
            pan.probeState = .changed
            input.moveCursor(pan)
        }
        let corner = CGPoint(x: 400, y: 300)

        // 1. The cursor that was out of sight is held in view, and the view scrolls under it to the end of the video.
        reset()
        guard canvas.displayedVideoFrame.minX == 0 else { return false }
        drag()
        guard isNear(cursorPoint(), corner), input.edgeScrollLink != nil else { return false }
        let reachedEnd = await wait { canvas.displayedVideoFrame.maxX <= 400.6 && canvas.displayedVideoFrame.maxY <= 300.6 }
        guard reachedEnd, isNear(cursorPoint(), corner), moves() >= 5 else { return false }
        guard canvas.pointerPosition.map({ $0.x > 0.99 && $0.y > 0.99 }) == true else { return false }
        // 2. At the end there is nothing more to show: the link stops, and so does the input.
        guard await wait(until: { input.edgeScrollLink == nil }) else { return false }
        let settled = events.count
        try? await Task.sleep(for: .milliseconds(100))
        guard events.count == settled else { return false }
        pan.probeState = .ended
        input.moveCursor(pan)

        // 3. Lifting the finger stops it where it is.
        reset()
        drag()
        guard await wait(until: { canvas.displayedVideoFrame.minX < -20 }), input.edgeScrollLink != nil else { return false }
        pan.probeState = .ended
        input.moveCursor(pan)
        guard input.edgeScrollLink == nil else { return false }
        let stoppedAt = canvas.displayedVideoFrame.minX
        try? await Task.sleep(for: .milliseconds(100))
        guard canvas.displayedVideoFrame.minX == stoppedAt else { return false }

        // 4. A tap, then a drag holds the button: the cursor drags along while the view scrolls.
        reset()
        drag(holdsButton: true)
        guard await wait(until: { drags() >= 5 }) else { return false }
        pan.probeState = .ended
        input.moveCursor(pan)
        guard input.edgeScrollLink == nil,
              count({ if case .mouseUp = $0 { true } else { false } }) == 1 else { return false }

        // 5. Switched off, nothing moves and the cursor is left where it is.
        reset()
        input.isEdgeScrollEnabled = false
        drag()
        try? await Task.sleep(for: .milliseconds(150))
        let isStill = canvas.displayedVideoFrame.minX == 0 && input.edgeScrollLink == nil
        pan.probeState = .ended
        input.moveCursor(pan)
        input.isEdgeScrollEnabled = true
        guard isStill else { return false }

        // 6. Leaving the mode stops a scroll in progress.
        reset()
        drag()
        guard input.edgeScrollLink != nil else { return false }
        input.touchMode = .oneFingerScroll
        guard input.edgeScrollLink == nil else { return false }

        // 7. Tap, then drag: the finger counts from when it went down, not from when it had moved far enough to drag.
        // Down 0.4 s after the tap but dragging 0.3 s later still holds the button; down after 0.6 s does not.
        func dragFromTouchDown(afterTap tapAge: TimeInterval, movesAfter delay: TimeInterval) async -> Bool {
            reset()
            let now = ProcessInfo.processInfo.systemUptime
            input.lastTapTime = now - tapAge
            input.lastTouchDownTime = now
            try? await Task.sleep(for: .seconds(delay))
            pan.probeState = .began
            input.moveCursor(pan)
            let holds = input.isHoldingButton
            pan.probeState = .ended
            input.moveCursor(pan)
            return holds
        }
        guard await dragFromTouchDown(afterTap: 0.4, movesAfter: 0.3) else { return false }
        let holdsWhenLate = await dragFromTouchDown(afterTap: 0.6, movesAfter: 0)
        return !holdsWhenLate
    }
    #endif

    // MARK: Fingers

    @objc private func touchedDown(_ recognizer: UILongPressGestureRecognizer) {
        switch recognizer.state {
        case .began:
            lastTouchDownTime = ProcessInfo.processInfo.systemUptime
            if momentumLink != nil {
                // The finger only stops a glide.
                stopMomentum()
                glideStoppedTime = lastTouchDownTime
                return
            }
            let location = recognizer.location(in: canvas)
            if isOverNavigator?(location) == true { return }
            feedback?.beginProgress(at: touchMode == .trackpad ? cursorCanvasPoint : location, duration: longPressDuration)
        case .ended, .cancelled, .failed:
            feedback?.cancelProgress()
        default:
            break
        }
    }

    /// Where the cursor is, in the canvas (the ring around it).
    private var cursorCanvasPoint: CGPoint {
        videoView.convert(videoView.point(for: cursor.position), to: canvas)
    }

    /// Whether the tap that just ended only stopped a glide.
    private var isGlideStopTap: Bool {
        ProcessInfo.processInfo.systemUptime - glideStoppedTime < Self.glideStopTapInterval
    }

    @objc private func tapped(_ recognizer: UITapGestureRecognizer) {
        if isGlideStopTap || padButton != nil { return }
        touched()
        let position = touchMode == .trackpad ? cursor.position : videoView.position(recognizer.location(in: videoView))
        lastTapTime = ProcessInfo.processInfo.systemUptime
        if isClickTaken(at: position) { return }
        click(.left, at: position, modifiers: modifiers(recognizer))
    }

    @objc private func twoFingerTapped(_ recognizer: UITapGestureRecognizer) {
        if isGlideStopTap || padButton != nil { return }
        touched()
        let position = touchMode == .trackpad ? cursor.position : videoView.position(recognizer.location(in: videoView))
        click(.right, at: position, modifiers: modifiers(recognizer))
    }

    /// A long press waits: lifting the finger where it was right-clicks, moving it on drags from where it was pressed.
    /// In trackpad mode the same happens at the cursor, which the finger then moves.
    @objc private func longPressed(_ recognizer: UILongPressGestureRecognizer) {
        let modifiers = modifiers(recognizer)
        if touchMode == .trackpad {
            cursorLongPressed(recognizer, modifiers: modifiers)
            return
        }
        let location = recognizer.location(in: videoView)
        let canvasLocation = recognizer.location(in: canvas)
        switch recognizer.state {
        case .began:
            touched()
            longPressStart = location
            isLongPressDragging = false
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            feedback?.markArmed(at: canvasLocation)
        case .changed:
            guard let start = longPressStart else { return }
            if isLongPressDragging {
                dragButton(to: videoView.position(location), modifiers: modifiers)
                feedback?.move(to: canvasLocation)
            } else if hypot(location.x - start.x, location.y - start.y) >= Self.longPressDragDistance {
                isLongPressDragging = true
                pressButton(at: videoView.position(start), modifiers: modifiers)
                dragButton(to: videoView.position(location), modifiers: modifiers)
                feedback?.markDragging(at: canvasLocation)
            }
        default:
            guard let start = longPressStart else { return }
            if isLongPressDragging {
                releaseButton(at: videoView.position(location), modifiers: modifiers)
            } else if recognizer.state == .ended {
                click(.right, at: videoView.position(start), modifiers: modifiers)
            }
            feedback?.finish()
            longPressStart = nil
            isLongPressDragging = false
        }
    }

    /// Trackpad mode: a long press lifted in place right-clicks at the cursor; moving on holds the button down and the
    /// finger drags the cursor, as after a tap (`moveCursor`).
    private func cursorLongPressed(_ recognizer: UILongPressGestureRecognizer, modifiers: UInt64) {
        let location = recognizer.location(in: canvas)
        switch recognizer.state {
        case .began:
            touched()
            longPressCanvasStart = location
            isLongPressDragging = false
            longPressOnlyMoves = padButton != nil
            if longPressOnlyMoves {
                lastTranslation = .zero
                return
            }
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            feedback?.markArmed(at: cursorCanvasPoint)
        case .changed:
            guard let start = longPressCanvasStart else { return }
            let translation = CGPoint(x: location.x - start.x, y: location.y - start.y)
            if longPressOnlyMoves {
                moveCursor(byTranslation: translation, modifiers: modifiers)
                return
            }
            if !isLongPressDragging {
                guard hypot(translation.x, translation.y) >= Self.longPressDragDistance else { return }
                isLongPressDragging = true
                isHoldingButton = true
                lastTranslation = .zero
                send(.mouseDown(button: .left, position: cursor.position, clickCount: 1, modifiers: modifiers))
                feedback?.markDragging(at: cursorCanvasPoint)
            }
            moveCursor(byTranslation: translation, modifiers: modifiers)
        default:
            guard longPressCanvasStart != nil else { return }
            stopEdgeScroll()
            if isLongPressDragging {
                send(.mouseUp(button: .left, position: cursor.position, clickCount: 1, modifiers: modifiers))
                isHoldingButton = false
            } else if recognizer.state == .ended, !longPressOnlyMoves {
                click(.right, at: cursor.position, modifiers: modifiers)
            }
            feedback?.finish()
            longPressCanvasStart = nil
            isLongPressDragging = false
            longPressOnlyMoves = false
        }
    }

    @objc private func dragged(_ recognizer: UIPanGestureRecognizer) {
        switch touchMode {
        // As in an iOS app: one finger scrolls (and glides on); a long press then a move drags (`longPressed`).
        case .oneFingerScroll: scroll(recognizer, isTouch: true)
        case .trackpad: moveCursor(recognizer)
        }
    }

    /// Trackpad mode: the finger moves the cursor; after a tap it drags with the button held.
    private func moveCursor(_ recognizer: UIPanGestureRecognizer) {
        let modifiers = modifiers(recognizer)
        switch recognizer.state {
        case .began:
            touched()
            lastTranslation = .zero
            // The finger went down after the tap (when it did not, as in the probes, it is going down now).
            let now = ProcessInfo.processInfo.systemUptime
            let fingerDownTime = lastTouchDownTime > lastTapTime ? lastTouchDownTime : now
            isHoldingButton = padButton == nil && fingerDownTime - lastTapTime < Self.tapDragInterval
            if isHoldingButton {
                send(.mouseDown(button: .left, position: cursor.position, clickCount: 1, modifiers: modifiers))
                feedback?.markDragging(at: cursorCanvasPoint)
            } else {
                feedback?.cancelProgress()
            }
        case .changed:
            // Counted in the canvas, which stays where it is: the video view moves while the view scrolls at its edge,
            // and a translation in its own coordinates would count that movement too.
            moveCursor(byTranslation: recognizer.translation(in: canvas), modifiers: modifiers)
        default:
            stopEdgeScroll()
            if isHoldingButton {
                send(.mouseUp(button: .left, position: cursor.position, clickCount: 1, modifiers: modifiers))
            }
            isHoldingButton = false
            feedback?.finish()
        }
    }

    /// Moves the cursor by how far a finger has gone since the gesture began (canvas points, counted from `lastTranslation`),
    /// and sends it as a drag while the button is held.
    private func moveCursor(byTranslation translation: CGPoint, modifiers: UInt64) {
        let scale = canvasPointsPerVideoPoint
        updateCursorAreas()
        let (dx, dy) = (translation.x - lastTranslation.x, translation.y - lastTranslation.y)
        if let points = remotePointsPerFingerPoint?(), remoteSize.width >= 1, remoteSize.height >= 1 {
            cursor.move(dx: dx, dy: dy, in: CGSize(width: remoteSize.width / points, height: remoteSize.height / points))
        } else {
            cursor.move(dx: dx / scale, dy: dy / scale, in: videoView.videoRect.size)
        }
        lastTranslation = translation
        if isEdgeScrollEnabled, let clamped = clampedToVisibleArea?(cursor.position) {
            cursor.translate(dx: clamped.x - cursor.position.x, dy: clamped.y - cursor.position.y)
        }
        lastPosition = cursor.position
        send(draggingButton.map { .mouseDrag(button: $0, position: cursor.position, modifiers: modifiers) }
            ?? .mouseMove(position: cursor.position, modifiers: modifiers))
        updateCursor()
        updateEdgeScroll(modifiers: modifiers)
    }

    /// How many canvas points a point of the video view takes: the zoom in keep mode, 1 where it is fitted.
    private var canvasPointsPerVideoPoint: CGFloat {
        let rect = videoView.videoRect
        guard rect.width > 0 else { return 1 }
        let width = videoView.convert(rect, to: canvas).width
        return width > 0 ? width / rect.width : 1
    }

    // MARK: Scrolling at the edges

    /// Starts scrolling the view while the cursor is in the band at the edge of the visible area, and stops it when it
    /// is not (or there is nothing more to show).
    private func updateEdgeScroll(modifiers: UInt64) {
        edgeScrollModifiers = modifiers
        guard isEdgeScrollEnabled, touchMode == .trackpad,
              let velocity = edgeScrollVelocity?(cursor.position), velocity != .zero else {
            stopEdgeScroll()
            return
        }
        guard edgeScrollLink == nil else { return }
        edgeScrollTime = 0
        let link = CADisplayLink(target: self, selector: #selector(edgeScrollTicked(_:)))
        link.add(to: .main, forMode: .common)
        edgeScrollLink = link
    }

    @objc private func edgeScrollTicked(_ link: CADisplayLink) {
        // A stall of a few frames must not make the view jump.
        let elapsed = min(edgeScrollTime == 0 ? link.duration : link.timestamp - edgeScrollTime, Self.longestEdgeScrollStep)
        edgeScrollTime = link.timestamp
        guard isEdgeScrollEnabled, touchMode == .trackpad,
              let velocity = edgeScrollVelocity?(cursor.position), velocity != .zero,
              let shift = scrollViewForEdge?(CGPoint(x: velocity.dx * elapsed, y: velocity.dy * elapsed)) else {
            stopEdgeScroll()
            return
        }
        // The cursor stays where it is on the screen, which is further on in the video.
        updateCursorAreas()
        cursor.translate(dx: shift.dx, dy: shift.dy)
        lastPosition = cursor.position
        send(draggingButton.map { .mouseDrag(button: $0, position: cursor.position, modifiers: edgeScrollModifiers) }
            ?? .mouseMove(position: cursor.position, modifiers: edgeScrollModifiers))
        updateCursor()
    }

    private func stopEdgeScroll() {
        edgeScrollLink?.invalidate()
        edgeScrollLink = nil
    }

    // MARK: Pointer

    @objc private func pointerClicked(_ recognizer: UITapGestureRecognizer) {
        touched()
        let position = pointerPosition(recognizer.location(in: videoView))
        // In trackpad mode the window's invisible close button is not there to take a mouse's click (review R6, 2026-12-03).
        if isClickTaken(at: position) { return }
        click(.left, at: position, modifiers: modifiers(recognizer))
    }

    @objc private func secondaryClicked(_ recognizer: UITapGestureRecognizer) {
        touched()
        click(.right, at: pointerPosition(recognizer.location(in: videoView)), modifiers: modifiers(recognizer))
    }

    @objc private func pointerDragged(_ recognizer: UIPanGestureRecognizer) {
        drag(recognizer)
    }

    @objc private func hovered(_ recognizer: UIHoverGestureRecognizer) {
        switch recognizer.state {
        case .began, .changed:
            let position = pointerPosition(recognizer.location(in: videoView))
            remotePointer = nil
            hoverPosition = position
            lastPosition = position
            send(.mouseMove(position: position, modifiers: modifiers(recognizer)))
        default:
            hoverPosition = nil
        }
        updateCursor()
    }

    @objc private func scrolled(_ recognizer: UIPanGestureRecognizer) {
        scroll(recognizer, isTouch: false)
    }

    // MARK: Shared

    /// Presses where the drag started, drags and releases where it ends (direct touches and the pointer).
    private func drag(_ recognizer: UIPanGestureRecognizer) {
        let modifiers = modifiers(recognizer)
        let location = recognizer.location(in: videoView)
        switch recognizer.state {
        case .began:
            touched()
            // The pan is recognized after some movement; the press belongs where the finger first touched.
            let translation = recognizer.translation(in: videoView)
            pressButton(at: pointerPosition(CGPoint(x: location.x - translation.x, y: location.y - translation.y)),
                        modifiers: modifiers)
            dragButton(to: pointerPosition(location), modifiers: modifiers)
        case .changed:
            dragButton(to: pointerPosition(location), modifiers: modifiers)
        default:
            releaseButton(at: pointerPosition(location), modifiers: modifiers)
        }
    }

    private func pressButton(at position: NormalizedPoint, modifiers: UInt64) {
        lastPosition = position
        send(.mouseMove(position: position, modifiers: modifiers))
        send(.mouseDown(button: .left, position: position, clickCount: 1, modifiers: modifiers))
    }

    private func dragButton(to position: NormalizedPoint, modifiers: UInt64) {
        lastPosition = position
        send(.mouseDrag(button: .left, position: position, modifiers: modifiers))
    }

    private func releaseButton(at position: NormalizedPoint, modifiers: UInt64) {
        lastPosition = position
        send(.mouseUp(button: .left, position: position, clickCount: 1, modifiers: modifiers))
    }

    /// Scrolls the remote window like a Mac trackpad (continuous, with phases). Content follows the fingers, as
    /// everywhere on iPad and iPhone, at their speed whatever size the video is shown at; after the fingers lift it
    /// glides on as momentum events (`startMomentum`). Two fingers in trackpad mode scroll at the cursor.
    func scroll(_ recognizer: UIPanGestureRecognizer, isTouch: Bool) {
        let translation = recognizer.translation(in: recognizer.view)
        let modifiers = modifiers(recognizer)
        switch recognizer.state {
        case .began, .changed:
            let isBeginning = recognizer.state == .began
            if isBeginning {
                stopMomentum()
                if isTouch { feedback?.cancelProgress() }
                // As a click: over a dialog in trackpad mode the dialog is the window input goes to, not its parent.
                (cursorOverlay?.onTouch ?? onTouch)?()
                scrollPosition = hoverPosition ?? (isTouch && touchMode == .trackpad
                    ? cursor.position : videoView.position(recognizer.location(in: videoView)))
                lastTranslation = .zero
                scrollRemainder = .zero
            }
            if isTouch { activeTouchScrollModifiers = modifiers }
            // The first event already carries the movement that began the gesture, as a trackpad's does. An empty first
            // event may let a scroll view lock the gesture to the vertical axis: suspected (not confirmed) reason why
            // horizontal swipes did not scroll a Finder column view (docs/found.md F-08).
            let scale = remoteScale(in: recognizer.view)
            let dx = (translation.x - lastTranslation.x) * scale + scrollRemainder.x
            let dy = (translation.y - lastTranslation.y) * scale + scrollRemainder.y
            lastTranslation = translation
            scrollRemainder = CGPoint(x: dx - dx.rounded(.towardZero), y: dy - dy.rounded(.towardZero))
            sendScroll(dx: dx, dy: dy, phase: isBeginning ? 1 : 2, momentumPhase: 0, modifiers: modifiers)
        default:
            if isTouch {
                guard activeTouchScrollModifiers != nil else { return }
                activeTouchScrollModifiers = nil
            }
            sendScroll(dx: 0, dy: 0, phase: 4, momentumPhase: 0, modifiers: modifiers)
            if recognizer.state == .ended {
                let velocity = recognizer.velocity(in: recognizer.view)
                let scale = remoteScale(in: recognizer.view)
                startMomentum(velocity: CGVector(dx: velocity.x * scale, dy: velocity.y * scale), modifiers: modifiers)
            }
        }
    }

    /// How many points of the remote window one point of `view` (the canvas) is: the video is not always shown at the
    /// window's size (zoomed out in Keep, or a window that did not fill the stage in Fit).
    private func remoteScale(in view: UIView?) -> Double {
        if let points = remotePointsPerFingerPoint?() { return points }
        guard let view else { return 1 }
        let displayed = videoView.convert(videoView.videoRect, to: view)
        return ScrollScale.remotePointsPerViewPoint(remoteWidth: remoteSize.width, displayedWidth: displayed.width)
    }

    private func sendScroll(dx: CGFloat, dy: CGFloat, phase: Int64, momentumPhase: Int64, modifiers: UInt64) {
        let deltaX = Int32(clamping: Int(dx.rounded(.towardZero)))
        let deltaY = Int32(clamping: Int(dy.rounded(.towardZero)))
        #if DEBUG
        if momentumPhase == 0 { scrollTrace.record(deltaX: deltaX, deltaY: deltaY, isEnd: phase == 4) }
        #endif
        send(.scroll(Scroll(position: scrollPosition, deltaX: deltaX, deltaY: deltaY, isContinuous: true,
                            scrollPhase: phase, momentumPhase: momentumPhase, modifiers: modifiers)))
    }

    // MARK: Momentum

    /// Starts the glide at the speed the fingers lifted off with (points of the remote window per second), unless
    /// that was slow.
    private func startMomentum(velocity: CGVector, modifiers: UInt64) {
        guard let glide = ScrollMomentum(velocity: velocity) else { return }
        momentum = glide
        momentumRemainder = .zero
        momentumModifiers = modifiers
        isMomentumStarted = false
        momentumTime = 0
        let link = CADisplayLink(target: self, selector: #selector(momentumTicked(_:)))
        link.add(to: .main, forMode: .common)
        momentumLink = link
    }

    @objc private func momentumTicked(_ link: CADisplayLink) {
        guard var glide = momentum else {
            stopMomentum()
            return
        }
        let elapsed = momentumTime == 0 ? link.duration : link.timestamp - momentumTime
        momentumTime = link.timestamp
        let moved = glide.step(elapsed: elapsed)
        momentum = glide
        let dx = moved.dx + momentumRemainder.x
        let dy = moved.dy + momentumRemainder.y
        momentumRemainder = CGPoint(x: dx - dx.rounded(.towardZero), y: dy - dy.rounded(.towardZero))
        sendScroll(dx: dx, dy: dy, phase: 0, momentumPhase: isMomentumStarted ? 2 : 1, modifiers: momentumModifiers)
        isMomentumStarted = true
        if glide.isFinished { stopMomentum() }
    }

    /// Ends a glide, telling the server (momentum end) when it had begun.
    private func stopMomentum() {
        guard let link = momentumLink else { return }
        link.invalidate()
        momentumLink = nil
        momentum = nil
        if isMomentumStarted {
            isMomentumStarted = false
            sendScroll(dx: 0, dy: 0, phase: 0, momentumPhase: 3, modifiers: momentumModifiers)
        }
    }

    private func click(_ button: MouseButton, at position: NormalizedPoint, modifiers: UInt64) {
        let count = button == .left
            ? clicks.click(at: videoView.point(for: position), time: ProcessInfo.processInfo.systemUptime) : 1
        lastPosition = position
        send(.mouseMove(position: position, modifiers: modifiers))
        send(.mouseDown(button: button, position: position, clickCount: count, modifiers: modifiers))
        send(.mouseUp(button: button, position: position, clickCount: count, modifiers: modifiers))
    }

    private func send(_ event: InputEvent) {
        if isWaitingForFingersUp { return }
        switch overlayRoute(for: event) {
        case .window: onInput?(event)
        case .overlay(let overlay, let event): overlay.onInput?(event)
        case .nowhere: break
        }
    }

    /// Where an event of the pointer goes (`overlayRoute`).
    private enum PointerRoute {
        case window
        case overlay(RemotePointerInput, InputEvent)
        /// The rest of a drag begun on a dialog that is gone.
        case nowhere
    }

    /// Trackpad mode: whether the window, or the dialog the cursor is over, takes a click itself (`takesClick`).
    private func isClickTaken(at position: NormalizedPoint) -> Bool {
        guard touchMode == .trackpad else { return false }
        if let hit = overlay(at: position) { return hit.input.takesClick?(hit.position) == true }
        return takesClick?(position) == true
    }

    /// Trackpad mode: the dialog an event of the cursor goes to, and the event at its place in the dialog's video. A
    /// button pressed on a dialog drags and is released there, and one pressed on the window stays with the window.
    private func overlayRoute(for event: InputEvent) -> PointerRoute {
        guard let position = event.pointerPosition else { return .window }
        let target: (input: RemotePointerInput, position: NormalizedPoint)?
        let isDialogGone: Bool
        if isButtonPressed {
            let pressed = pressedOverlay.flatMap { $0.videoView.window == nil ? nil : $0 }
            target = pressed.map { ($0, self.position(position, in: $0)) }
            isDialogGone = isPressedOnOverlay && pressed == nil
        } else {
            target = overlay(at: position)
            isDialogGone = false
        }
        switch event {
        case .mouseDown:
            isButtonPressed = true
            pressedOverlay = target?.input
            isPressedOnOverlay = target != nil
        case .mouseUp:
            isButtonPressed = false
            pressedOverlay = nil
            isPressedOnOverlay = false
        default:
            break
        }
        if isDialogGone { return .nowhere }
        guard let target else { return .window }
        return .overlay(target.input, event.moved(to: target.position))
    }

    /// The position of a hardware pointer's point: inside this window's video, or, over a dialog's video reaching
    /// outside it, unclamped, so that `overlayRoute` finds the dialog there instead of this window's edge (agy R24). A
    /// drag begun on a dialog stays unclamped when it leaves the dialog too: the dialog clamps it to its own edge (F13).
    private func pointerPosition(_ point: CGPoint) -> NormalizedPoint {
        let video = videoView.videoRect
        let isDraggingDialog = isButtonPressed && isPressedOnOverlay
        guard !video.contains(point), video.width > 0, video.height > 0, !isButtonPressed || isPressedOnOverlay,
              isDraggingDialog || isOverOverlay(point) else { return videoView.position(point) }
        return NormalizedPoint(x: (point.x - video.minX) / video.width, y: (point.y - video.minY) / video.height)
    }

    /// Trackpad mode: whether a point of this window's video view is over a dialog's video, which may reach outside
    /// this window's video (agy R24).
    private func isOverOverlay(_ point: CGPoint) -> Bool {
        guard touchMode == .trackpad, !isOverlay, let overlays = overlays?() else { return false }
        return overlays.contains { candidate in
            candidate.videoView.window != nil
                && candidate.videoView.videoRect.contains(videoView.convert(point, to: candidate.videoView))
        }
    }

    /// Trackpad mode: the topmost dialog whose video is under a position of this window's video, and the position there.
    private func overlay(at position: NormalizedPoint) -> (input: RemotePointerInput, position: NormalizedPoint)? {
        guard touchMode == .trackpad, !isOverlay, let overlays = overlays?(), !overlays.isEmpty else { return nil }
        let point = videoView.point(for: position)
        for candidate in overlays.reversed() where candidate.videoView.window != nil {
            let local = videoView.convert(point, to: candidate.videoView)
            if candidate.videoView.videoRect.contains(local) { return (candidate, candidate.videoView.position(local)) }
        }
        return nil
    }

    /// A position of this window's video where it is in a dialog's video.
    private func position(_ position: NormalizedPoint, in overlay: RemotePointerInput) -> NormalizedPoint {
        overlay.videoView.position(videoView.convert(videoView.point(for: position), to: overlay.videoView))
    }

    /// A dialog: shows its window's cursor over it, or hides it (nil).
    private func showLentCursor(_ position: NormalizedPoint?) {
        lentCursorPosition = position
        if touchMode == .trackpad { videoView.setCursorPosition(position) }
    }

    /// Modifier keys held on a hardware keyboard during the gesture (shift-click and the like).
    private func modifiers(_ recognizer: UIGestureRecognizer) -> UInt64 {
        HIDKeyMap.modifierFlags(fromUIKit: recognizer.modifierFlags.rawValue) | (softModifiers?() ?? 0)
    }

    /// A dialog came over this window or went: the cursor resting where it is is drawn on the dialog now under it, or
    /// on this window again once the dialog it was lent to is gone (review c31532d..09b174a, agy R12).
    func refreshCursor() {
        updateCursorAreas()
        updateCursor()
    }

    /// Trackpad mode: the server's pointer was moved by another client or by its own mouse, over this window or (`dialog`) over
    /// one of its dialogs: the cursor goes there. Not under a finger that moves it, or while it holds a button.
    func takeCursor(to position: NormalizedPoint, in dialog: RemotePointerInput?) {
        touchMode = .trackpad
        let isMoving = [fingerDrag, pad?.fingerDrag].contains { $0?.state == .began || $0?.state == .changed }
        guard !isMoving, draggingButton == nil, longPressCanvasStart == nil, edgeScrollLink == nil else { return }
        var position = position
        let video = videoView.videoRect
        if let dialog, video.width > 0, video.height > 0 {
            let point = dialog.videoView.convert(dialog.videoView.point(for: position), to: videoView)
            position = NormalizedPoint(x: (point.x - video.minX) / video.width, y: (point.y - video.minY) / video.height)
        }
        cursor = VirtualCursor(position: position)
        updateCursorAreas(isPositionNew: true)
        lastPosition = cursor.position
        updateCursor()
    }

    /// Trackpad mode: the dialogs' videos, as shares of this window's video, are where the cursor may go besides it, so
    /// that it reaches the parts of a dialog outside this window (I-63). They are one point short on the right and at the
    /// bottom: `overlay(at:)` does not count those edges as the dialog's, and the cursor there would go to this window.
    /// `isPositionNew`: the cursor did not get where it is by a finger, so it is kept in the areas whether or not they changed.
    private func updateCursorAreas(isPositionNew: Bool = false) {
        let video = videoView.videoRect
        guard touchMode == .trackpad, !isOverlay, video.width > 0, video.height > 0, let overlays = overlays?() else {
            if isPositionNew || !cursor.areas.isEmpty { cursor.setAreas([]) }
            return
        }
        let areas = overlays.compactMap { candidate -> CGRect? in
            guard candidate.videoView.window != nil else { return nil }
            let rect = candidate.videoView.convert(candidate.videoView.videoRect, to: videoView)
            // Half a point inside on the left and at the top too, so that rounding keeps the cursor on the dialog (F16).
            guard rect.width > 2, rect.height > 2 else { return nil }
            return CGRect(x: (rect.minX + 0.5 - video.minX) / video.width,
                          y: (rect.minY + 0.5 - video.minY) / video.height,
                          width: (rect.width - 1.5) / video.width, height: (rect.height - 1.5) / video.height)
        } + (neighborAreas?() ?? [])
        if isPositionNew || areas != cursor.areas { cursor.setAreas(areas) }
    }

    /// The cursor is drawn where the pointer is, and always in trackpad mode.
    private func updateCursor() {
        if isOverlay, touchMode == .trackpad {
            videoView.setCursorPosition(lentCursorPosition)
            return
        }
        // Over a dialog the cursor is drawn there: the dialog's canvas covers this one.
        let shown = hoverPosition ?? (touchMode == .trackpad ? cursor.position : remotePointer)
        let hit = shown.flatMap { overlay(at: $0) }
        if cursorOverlay !== hit?.input { cursorOverlay?.showLentCursor(nil) }
        cursorOverlay = hit?.input
        hit?.input.showLentCursor(hit?.position)
        videoView.setCursorPosition(hit == nil ? shown : nil)
        if touchMode == .trackpad { feedback?.move(to: cursorCanvasPoint) }
    }

    // MARK: UIGestureRecognizerDelegate

    func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        if isTouchDown(gestureRecognizer) || isThreeFingerPan(gestureRecognizer) { return true }
        if isWaitingForFingersUp, (touchRecognizers + (pad?.touchRecognizers ?? [])).contains(where: { $0 === gestureRecognizer }) { return false }
        // Clicks and drags where the finger or pointer is start on the video only: around a window that did not grow
        // to fill the stage they reached the window's edge, and Windows put them on what is next to it (the taskbar).
        let isPointer = gestureRecognizer.allowedTouchTypes == Self.pointerTouches
        let isFinger = gestureRecognizer.allowedTouchTypes == Self.directTouches
        if isPointer || isFinger, isOverNavigator?(gestureRecognizer.location(in: canvas)) == true { return false }
        let isDirectFinger = isFinger && touchMode != .trackpad
        guard isPointer || isDirectFinger else { return true }
        let location = gestureRecognizer.location(in: videoView)
        // A dialog's video reaching outside this window's is a place to click too: its events go to the dialog.
        return videoView.videoRect.contains(location) || isOverOverlay(location)
    }

    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                           shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer) -> Bool {
        if gestureRecognizer is UIHoverGestureRecognizer || otherGestureRecognizer is UIHoverGestureRecognizer { return true }
        if isTouchDown(gestureRecognizer) || isTouchDown(otherGestureRecognizer) { return true }
        // Three fingers may come while one or two are already doing something: they take over (`threeFingersPanned`).
        if isThreeFingerPan(gestureRecognizer) || isThreeFingerPan(otherGestureRecognizer) { return true }
        // Trackpad mode: a second finger may arrive while the first is moving the cursor, and the two-finger scroll takes
        // over. In touch mode one finger scrolls and two fingers move the view, which never run together.
        guard touchMode == .trackpad else { return false }
        let pair = [gestureRecognizer, otherGestureRecognizer]
        return pair.contains { $0 === fingerDrag || $0 === pad?.fingerDrag } && pair.contains { $0 === twoFingerPan || $0 === pad?.twoFingerPan }
    }

    private func isTouchDown(_ recognizer: UIGestureRecognizer) -> Bool {
        recognizer === touchDown || recognizer === pad?.touchDown
    }

    private func isThreeFingerPan(_ recognizer: UIGestureRecognizer) -> Bool {
        recognizer === threeFingerPan || recognizer === pad?.threeFingerPan
    }

    // MARK: UIPointerInteractionDelegate

    func pointerInteraction(_ interaction: UIPointerInteraction, styleFor region: UIPointerRegion) -> UIPointerStyle? {
        .hidden()
    }
}

#if DEBUG
/// One line per finger scroll in the log (category `scroll`): how evenly the events went out, to tell stutter that
/// starts here from stutter on the way or at the server.
private struct ScrollTrace {
    private static let logger = Logger(subsystem: "com.dmng.deskmelt", category: "scroll")
    private var count = 0
    private var last: TimeInterval?
    private var maxGap: TimeInterval = 0
    private var total = (x: 0, y: 0)

    mutating func record(deltaX: Int32, deltaY: Int32, isEnd: Bool) {
        let now = ProcessInfo.processInfo.systemUptime
        if let last { maxGap = max(maxGap, now - last) }
        last = now
        count += 1
        total.x += Int(deltaX)
        total.y += Int(deltaY)
        guard isEnd else { return }
        let (events, gap, sum) = (count, Int(maxGap * 1000), total)
        Self.logger.debug("scroll: \(events) events, max gap \(gap) ms, total \(sum.x),\(sum.y)")
        self = ScrollTrace()
    }
}
#endif

private extension InputEvent {
    /// Where a pointer event happens, or nil for keys.
    var pointerPosition: NormalizedPoint? {
        switch self {
        case .mouseMove(let position, _), .mouseDown(_, let position, _, _), .mouseUp(_, let position, _, _),
             .mouseDrag(_, let position, _):
            position
        case .scroll(let scroll):
            scroll.position
        case .key, .flagsChanged, .text:
            nil
        }
    }

    /// The same event at another position.
    func moved(to position: NormalizedPoint) -> InputEvent {
        switch self {
        case .mouseMove(_, let modifiers):
            return .mouseMove(position: position, modifiers: modifiers)
        case .mouseDown(let button, _, let clickCount, let modifiers):
            return .mouseDown(button: button, position: position, clickCount: clickCount, modifiers: modifiers)
        case .mouseUp(let button, _, let clickCount, let modifiers):
            return .mouseUp(button: button, position: position, clickCount: clickCount, modifiers: modifiers)
        case .mouseDrag(let button, _, let modifiers):
            return .mouseDrag(button: button, position: position, modifiers: modifiers)
        case .scroll(var scroll):
            scroll.position = position
            return .scroll(scroll)
        case .key, .flagsChanged, .text:
            return self
        }
    }
}
