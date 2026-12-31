@preconcurrency import AVFoundation
import DMClient
import DMInput
import UIKit

/// A remote window's place on the stage. In fit mode the video fills it (the remote window is resized to match);
/// in keep mode the video has the remote window's size in points, scaled to fit, and pinching zooms it. Two fingers
/// always scroll the remote window; the visible part of the video is moved with the map `navigator` (the stage draws
/// it and reports where in `navigatorFrame`; touches there are handled here, so that a pinch starting over it still
/// reaches the canvas) or by the pinch. Zoom and pan are done here rather than by `UIScrollView`, whose pinch was
/// recognized but did not zoom inside the SwiftUI stage (iOS 27, 2026-10-27).
/// While the software keyboard and the text bar cover the bottom (`obscuredBottom`), the canvas keeps its size (a fitted
/// remote window is not resized) and the video moves up so that the remote caret, or else where the pointer last was,
/// stays above them (`KeyboardViewport`); the map moves it as well.
/// Mouse input comes from `RemotePointerInput`, keys from the video view.
final class RemoteCanvasView: UIView, UIGestureRecognizerDelegate {
    private static let maximumZoom: CGFloat = 4
    /// The longer side of the map, in points.
    private static let maximumNavigatorSide: CGFloat = 120
    /// How long the map stays after the visible part last changed or the window was last touched away from it; then it
    /// fades, and touches where it was reach the remote window. UI tests set it with `-DMNavigatorFadeDelay`.
    private static let navigatorFadeDelay: TimeInterval = {
        #if DEBUG
        let delay = UserDefaults.standard.double(forKey: "DMNavigatorFadeDelay")
        if delay > 0 { return delay }
        #endif
        return 2.5
    }()

    let videoView = RemoteVideoView()
    /// The ring that shows what a touch is turning into (long press, drag), above the video.
    private let pointerFeedback = PointerFeedbackView()
    var sizeMode: WindowSizeMode {
        didSet {
            if sizeMode != oldValue {
                zoom = 1
                offset = .zero
            }
            setNeedsLayout()
        }
    }
    /// The remote window's size in points.
    var remoteSize: CGSize = .zero {
        didSet {
            guard remoteSize != oldValue else { return }
            pointerInput.remoteSize = remoteSize
            setNeedsLayout()
        }
    }
    /// The space the canvas has, in points; fit mode resizes the remote window to it.
    var onSizeChange: ((CGSize) -> Void)?
    var onInput: ((InputEvent) -> Void)? {
        didSet {
            pointerInput.onInput = onInput
            videoView.keyboard.onInput = onInput
        }
    }
    /// Any touch or click; the window becomes the one input goes to.
    /// Three fingers swiped up over the window (G-102).
    var onThreeFingerSwipeUp: (() -> Void)? {
        didSet { pointerInput.onThreeFingerSwipeUp = onThreeFingerSwipeUp }
    }
    var onTouch: (() -> Void)? {
        didSet { pointerInput.onTouch = onTouch }
    }
    /// A click of the trackpad's cursor the window takes itself (`RemotePointerInput.takesClick`).
    var takesClick: ((NormalizedPoint) -> Bool)? {
        didSet { pointerInput.takesClick = takesClick }
    }
    /// Trackpad mode: the canvases of the dialogs floating over this one, the topmost last; the cursor goes over them
    /// (`RemotePointerInput.overlays`).
    var overlayCanvases: (() -> [RemoteCanvasView])? {
        didSet {
            pointerInput.overlays = overlayCanvases.map { canvases in { canvases().map(\.pointerInput) } }
        }
    }
    /// A dialog's canvas, which floats over its window's: in trackpad mode it takes no touches and draws the window's cursor.
    var floatsOverWindow: Bool {
        get { pointerInput.isOverlay }
        set { pointerInput.isOverlay = newValue }
    }
    /// The video moved or changed size on the canvas (layout, zoom, pan); dialogs are placed after it.
    var onVideoFrameChange: (() -> Void)?
    /// Where the stage draws the map of the video, in this view's coordinates (nil: not drawn). Touches on it move the
    /// visible part of the video instead of reaching the remote window, while it is shown.
    var navigatorFrame: CGRect?
    /// Whether the map is shown or has faded (`navigatorFadeDelay`); `navigatorFrame` keeps its place meanwhile.
    private(set) var isNavigatorShown = false
    var onNavigatorVisibilityChange: (() -> Void)?
    /// The map when the video last moved, to tell whether the visible part changed.
    private var lastNavigator: ViewportNavigator?
    private var navigatorFadeTimer: Timer?

    /// How much of the bottom of the canvas the software keyboard and the text bar cover, in points.
    var obscuredBottom: CGFloat = 0 {
        didSet {
            guard obscuredBottom != oldValue else { return }
            if (obscuredBottom > 0) != (oldValue > 0) { onCoveredChange?(obscuredBottom > 0) }
            updateKeyboardShift()
            // The map shows what the keyboard covers, even when the video did not move.
            videoFrameChanged()
        }
    }
    private lazy var keyboardCoverageUpdates = KeyboardViewport.CoverageUpdates { [weak self] height in
        self?.obscuredBottom = height
    }

    /// Updating coverage can publish the stage's layout revision; defer it and keep the latest request.
    func scheduleKeyboardCoverage(_ height: CGFloat) {
        keyboardCoverageUpdates.schedule(height)
    }

    /// The keyboard or the text bar started (true) or stopped covering part of the canvas.
    var onCoveredChange: ((Bool) -> Void)?
    /// The remote window's text caret, in remote points from its top-left corner, while the server reports it.
    var caretRect: CGRect? {
        didSet { if caretRect != oldValue { updateKeyboardShift() } }
    }

    /// Where the remote window's video is shown, in this view's coordinates.
    var displayedVideoFrame: CGRect {
        videoView.convert(videoView.videoRect, to: self)
    }
    var touchMode: TouchMode {
        get { pointerInput.touchMode }
        set { pointerInput.touchMode = newValue }
    }
    /// Whether the video scrolls by itself while the trackpad cursor is near the edge of the visible area (I-35).
    /// How long a finger rests before it is a long press (`ClientSettings.longPressDuration`).
    var longPressDuration: TimeInterval {
        get { pointerInput.longPressDuration }
        set { pointerInput.longPressDuration = newValue }
    }
    var isEdgeScrollEnabled: Bool {
        get { pointerInput.isEdgeScrollEnabled }
        set { pointerInput.isEdgeScrollEnabled = newValue }
    }
    /// Where the pointer is or last clicked or dragged (the cursor in trackpad mode); the key palette's mouse actions act there.
    var pointerPosition: NormalizedPoint? { pointerInput.focusPosition }
    /// Where else the cursor goes besides the video and the dialogs, in shares of the video: the screens beside an entire one,
    /// with the controls only.
    var neighborAreas: (() -> [CGRect])? {
        didSet { pointerInput.neighborAreas = neighborAreas }
    }
    var remotePointsPerFingerPoint: (() -> Double?)? {
        didSet { pointerInput.remotePointsPerFingerPoint = remotePointsPerFingerPoint }
    }
    /// The server's pointer moved without this device (`RemotePointerInput.takeCursor`).
    func takeCursor(to position: NormalizedPoint, in dialog: RemoteCanvasView? = nil) {
        pointerInput.takeCursor(to: position, in: dialog?.pointerInput)
    }
    /// Touch mode: the pointer another client moves over this window, until this device is used (nil: gone).
    func showRemotePointer(_ position: NormalizedPoint?) { pointerInput.remotePointer = position }

    /// Moves the zoomed-in video so that a point of this canvas's, or a dialog's, video is in sight.
    func reveal(_ position: NormalizedPoint, in canvas: RemoteCanvasView) {
        guard pinchStart == nil, panStart == nil, navigatorDrag == nil, bounds.width >= 1, bounds.height >= 1 else { return }
        let point = canvas.videoView.convert(canvas.videoView.point(for: position), to: self)
        let area = visibleArea
        let delta = CGPoint(x: point.x - min(max(point.x, area.minX), area.maxX), y: point.y - min(max(point.y, area.minY), area.maxY))
        if delta != .zero { _ = scrollViewForEdge(by: delta) }
    }
    /// The trackpad below the fold moves this canvas's cursor.
    func attach(trackpad view: UIView) { pointerInput.attach(trackpad: view) }
    func detach(trackpad view: UIView) { pointerInput.detach(trackpad: view) }
    /// The mouse buttons and the wheel beside that trackpad, at the cursor.
    func pressPadButton(_ button: MouseButton) { pointerInput.pressPadButton(button) }
    func releasePadButton(_ button: MouseButton) { pointerInput.releasePadButton(button) }
    func turnPadWheel(notches: Int) { pointerInput.turnPadWheel(notches: notches) }
    /// Modifiers held on the keyboard below the fold, for what the fingers do here.
    var softModifiers: (() -> UInt64)? {
        didSet { pointerInput.softModifiers = softModifiers }
    }
    /// Whether this surface currently accepts file drops from another app.
    var canAcceptFileDrop: (() -> Bool)?
    /// Called as dragged files enter or leave the canvas.
    var onDropTargetChange: ((Bool) -> Void)?
    /// Files dropped onto the canvas at a normalized remote position.
    var onDropFiles: (([UIDragItem], NormalizedPoint) -> Void)?

    private var reportedSize: CGSize?
    private var zoom: CGFloat = 1
    /// The zoom that shows the whole window (never above 1).
    private var minimumZoom: CGFloat = 1
    /// Top-left corner of the visible part of the zoomed video; negative while the video is smaller than the canvas.
    private var offset: CGPoint = .zero
    /// Canvas and remote size the zoom range was set for. Layout also runs while pinching; the zoom is only
    /// adjusted when one of the sizes changes, or it would snap back to showing the whole window.
    private var zoomRangeSizes: (canvas: CGSize, remote: CGSize)?
    /// Zoom at the start of the pinch, and the point of the video (in remote points) under the fingers.
    private var pinchStart: (zoom: CGFloat, anchor: CGPoint)?
    /// How far the video is moved up to keep the focus above the keyboard.
    private var keyboardShift: CGFloat = 0
    private var panStart: (offset: CGPoint, shift: CGFloat)?
    private let pinch = UIPinchGestureRecognizer()
    /// Touching the map: down, move, up (a long press without the wait).
    private let navigatorPress = UILongPressGestureRecognizer()
    /// Where the touch on the map began, how far the visible part was moved at once by touching outside its frame
    /// (canvas points), and the map as it was then.
    private var navigatorDrag: (start: CGPoint, base: CGPoint, navigator: ViewportNavigator)?
    private lazy var pointerInput = RemotePointerInput(canvas: self, videoView: videoView)

    /// A dialog came over this window or went (`RemotePointerInput.refreshCursor`).
    func refreshCursorOverDialogs() {
        pointerInput.refreshCursor()
    }

    init(sizeMode: WindowSizeMode) {
        self.sizeMode = sizeMode
        super.init(frame: .zero)
        backgroundColor = .black
        clipsToBounds = true
        isMultipleTouchEnabled = true
        videoView.isMultipleTouchEnabled = true
        addSubview(videoView)
        addSubview(pointerFeedback)
        pinch.addTarget(self, action: #selector(pinched(_:)))
        // One finger belongs to the remote window; two fingers scroll it.
        let pan = UIPanGestureRecognizer(target: self, action: #selector(twoFingersScrolled(_:)))
        pan.minimumNumberOfTouches = 2
        pan.maximumNumberOfTouches = 2
        for recognizer in [pinch, pan] as [UIGestureRecognizer] {
            recognizer.allowedTouchTypes = RemotePointerInput.directTouches
            recognizer.delegate = self
            addGestureRecognizer(recognizer)
        }
        navigatorPress.addTarget(self, action: #selector(navigatorPressed(_:)))
        navigatorPress.minimumPressDuration = 0
        navigatorPress.allowableMovement = .greatestFiniteMagnitude
        navigatorPress.allowedTouchTypes = RemotePointerInput.directTouches + RemotePointerInput.pointerTouches
        navigatorPress.delegate = self
        addGestureRecognizer(navigatorPress)
        _ = pointerInput
        pointerInput.twoFingerPan = pan
        pointerInput.pinch = pinch
        pointerInput.feedback = pointerFeedback
        pointerInput.isOverNavigator = { [weak self] in self?.isOverNavigator($0) ?? false }
        pointerInput.edgeScrollVelocity = { [weak self] in self?.edgeScrollVelocity(for: $0) ?? .zero }
        pointerInput.scrollViewForEdge = { [weak self] in self?.scrollViewForEdge(by: $0) ?? .zero }
        pointerInput.clampedToVisibleArea = { [weak self] in self?.clampedToVisibleArea($0) ?? $0 }
        addInteraction(UIDropInteraction(delegate: self))
        // UI tests read the zoom and the keyboard shift from here (`updateAccessibilityValue`).
        accessibilityIdentifier = "RemoteCanvas"
        isAccessibilityElement = true
    }

    #if DEBUG
    /// Demo probes only (`-DMEdgeScrollProbe`): zoomed in, with the top left of the video visible.
    func probeShowTopLeft(zoom value: CGFloat) {
        zoom = value
        offset = .zero
        applyZoom()
    }
    var probePointerInput: RemotePointerInput { pointerInput }
    func probeTwoFingersScrolled(_ recognizer: UIPanGestureRecognizer) { twoFingersScrolled(recognizer) }
    #endif

    #if DEBUG
    /// Demo runs only: UI tests read who owns the keyboard right now (a read, it takes nothing).
    override var accessibilityLabel: String? {
        get { DemoWindow.isRequested ? "keyboardFocus=" + (videoView.isFirstResponder ? "video" : "other") : super.accessibilityLabel }
        set { super.accessibilityLabel = newValue }
    }
    #endif

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        pointerFeedback.frame = bounds
        switch sizeMode {
        case .fit: layoutToFit()
        case .keep: layoutKeepingSize()
        }
        // Rotation or a new remote size may leave less to move.
        let maximum = maximumKeyboardShift
        if keyboardShift > maximum {
            keyboardShift = maximum
            placeVideo()
        }
        if bounds.size != reportedSize, bounds.width >= 1, bounds.height >= 1 {
            reportedSize = bounds.size
            onSizeChange?(bounds.size)
        }
        videoFrameChanged()
    }

    private func layoutToFit() {
        zoomRangeSizes = nil
        minimumZoom = 1
        if zoom > minimumZoom + 0.001 {
            // Zoomed in by pinching: the video is placed by zoom and offset, as in Keep mode.
            applyZoom()
            return
        }
        zoom = 1
        offset = .zero
        videoView.transform = .identity
        videoView.frame = bounds.offsetBy(dx: 0, dy: -keyboardShift)
        updateAccessibilityValue()
    }

    private func placeVideo() {
        switch sizeMode {
        case .fit: layoutToFit()
        case .keep: applyZoom()
        }
    }

    private func layoutKeepingSize() {
        guard remoteSize.width >= 1, remoteSize.height >= 1, bounds.width >= 1, bounds.height >= 1 else { return }
        if let sizes = zoomRangeSizes, sizes.canvas == bounds.size, sizes.remote == remoteSize { return }
        let wasShowingAll = zoomRangeSizes == nil || zoom <= minimumZoom + 0.001
        zoomRangeSizes = (bounds.size, remoteSize)
        if videoView.bounds.size != remoteSize {
            videoView.transform = .identity
            videoView.bounds = CGRect(origin: .zero, size: remoteSize)
        }
        minimumZoom = min(bounds.width / remoteSize.width, bounds.height / remoteSize.height, 1)
        if wasShowingAll { zoom = minimumZoom }
        applyZoom()
    }

    /// Places the video for `zoom` and `offset`, after keeping both in range: a video smaller than the canvas stays
    /// in the middle, a larger one cannot be panned past its edges.
    private func applyZoom() {
        if sizeMode == .fit, zoom <= minimumZoom + 0.001 {
            // Back to the whole window: the plain Fit layout.
            layoutToFit()
            videoFrameChanged()
            return
        }
        let base = zoomBaseSize
        zoom = min(max(zoom, minimumZoom), max(minimumZoom, Self.maximumZoom))
        let content = CGSize(width: base.width * zoom, height: base.height * zoom)
        offset.x = Self.clamp(offset.x, content: content.width, visible: bounds.width)
        offset.y = Self.clamp(offset.y, content: content.height, visible: bounds.height)
        if sizeMode == .fit, videoView.bounds.size != base {
            videoView.transform = .identity
            videoView.bounds = CGRect(origin: .zero, size: base)
        }
        videoView.transform = CGAffineTransform(scaleX: zoom, y: zoom)
        videoView.center = CGPoint(x: content.width / 2 - offset.x, y: content.height / 2 - offset.y - keyboardShift)
        updateAccessibilityValue()
        videoFrameChanged()
    }

    /// The size the video has before the zoom: the remote window's in Keep mode, the canvas's in Fit mode.
    private var zoomBaseSize: CGSize { sizeMode == .keep ? remoteSize : bounds.size }

    /// Whether the video is placed by zoom and offset: always in Keep mode, in Fit mode only while zoomed in.
    private var usesZoomLayout: Bool { sizeMode == .keep || zoom > minimumZoom + 0.001 }

    /// Whether the video is zoomed in (or, in Keep mode, shown larger than whole) from the whole window.
    var canResetZoom: Bool { zoom > minimumZoom + 0.001 }

    /// Shows the whole window again.
    func resetZoom() {
        zoom = minimumZoom
        offset = .zero
        applyZoom()
    }

    /// UI tests read the zoom and the keyboard shift from here.
    private func updateAccessibilityValue() {
        accessibilityValue = String(format: "%.2f, %.0f", zoom, keyboardShift)
    }

    // MARK: Keyboard

    /// The most the video can move up: until its bottom is above the keyboard. Only the part of the video on the canvas
    /// counts; a zoomed-in video is panned to the rest.
    private var maximumKeyboardShift: CGFloat {
        guard obscuredBottom > 0 else { return 0 }
        let video = displayedVideoFrame.offsetBy(dx: 0, dy: keyboardShift).intersection(bounds)
        guard !video.isNull else { return 0 }
        return KeyboardViewport.maximumShift(videoFrame: video, visibleHeight: bounds.height - obscuredBottom)
    }

    /// What is being typed into, in this view's coordinates without the keyboard shift: the remote caret, or where the
    /// pointer last was.
    private var focusRect: CGRect? {
        let rect: CGRect
        if let caretRect, remoteSize.width > 0, remoteSize.height > 0 {
            let topLeft = videoView.point(for: NormalizedPoint(x: caretRect.minX / remoteSize.width,
                                                               y: caretRect.minY / remoteSize.height))
            let bottomRight = videoView.point(for: NormalizedPoint(x: caretRect.maxX / remoteSize.width,
                                                                   y: caretRect.maxY / remoteSize.height))
            rect = videoView.convert(CGRect(x: topLeft.x, y: topLeft.y, width: bottomRight.x - topLeft.x,
                                            height: bottomRight.y - topLeft.y), to: self)
        } else if let position = pointerInput.focusPosition {
            let point = videoView.convert(videoView.point(for: position), to: self)
            rect = CGRect(x: point.x, y: point.y - 10, width: 1, height: 20)
        } else {
            return nil
        }
        return rect.offsetBy(dx: 0, dy: keyboardShift)
    }

    /// Moves the video so that the focus is above the keyboard, or back down when the keyboard goes away.
    private func updateKeyboardShift() {
        let shift: CGFloat
        if obscuredBottom > 0, bounds.height > obscuredBottom {
            let video = displayedVideoFrame.offsetBy(dx: 0, dy: keyboardShift).intersection(bounds)
            shift = video.isNull ? 0 : KeyboardViewport.shift(current: keyboardShift, videoFrame: video,
                                                               visibleHeight: bounds.height - obscuredBottom, focus: focusRect)
        } else {
            shift = 0
        }
        guard shift != keyboardShift else { return }
        keyboardShift = shift
        UIView.animate(withDuration: 0.25) {
            self.placeVideo()
            self.videoFrameChanged()
        }
    }

    private static func clamp(_ offset: CGFloat, content: CGFloat, visible: CGFloat) -> CGFloat {
        content <= visible ? -(visible - content) / 2 : min(max(offset, 0), content - visible)
    }

    @objc private func pinched(_ recognizer: UIPinchGestureRecognizer) {
        switch recognizer.state {
        case .began:
            pointerInput.cancelFeedbackProgress()
            pinchStart = (zoom, recognizer.location(in: videoView))
        case .changed:
            guard let start = pinchStart else { return }
            zoom = start.zoom * recognizer.scale
            applyZoom()
            // Keep the point that was under the fingers there.
            let finger = recognizer.location(in: self)
            offset = CGPoint(x: start.anchor.x * zoom - finger.x, y: start.anchor.y * zoom - finger.y)
            applyZoom()
        default:
            pinchStart = nil
        }
    }

    @objc private func twoFingersScrolled(_ recognizer: UIPanGestureRecognizer) {
        // Trackpad mode scrolls with two fingers. In touch mode one finger scrolls the remote window, so two fingers move
        // the zoomed-in view and send nothing.
        guard touchMode == .oneFingerScroll else {
            pointerInput.scroll(recognizer, isTouch: true)
            return
        }
        switch recognizer.state {
        case .began:
            pointerInput.noteViewTouch()
            beginMovingView()
        case .changed:
            guard panStart != nil else { return }
            // The content follows the fingers: the visible part moves the other way.
            let translation = recognizer.translation(in: self)
            moveView(by: CGPoint(x: -translation.x, y: -translation.y))
        default:
            endMovingView()
        }
    }

    // MARK: Moving the view

    /// The map of the video and its visible part, or nil while all of the video is visible.
    var navigator: ViewportNavigator? {
        guard bounds.width >= 1, bounds.height >= 1 else { return nil }
        let visible = visibleArea
        let side = min(Self.maximumNavigatorSide, 0.3 * min(visible.width, visible.height))
        return ViewportNavigator(videoFrame: displayedVideoFrame, visibleArea: visible, maximumSide: side)
    }

    /// Tells the stage that the video moved, and shows the map again when that changed it.
    private func videoFrameChanged() {
        // A cursor drawn on the stage's layer does not move with the video by itself.
        videoView.refreshCursor()
        onVideoFrameChange?()
        let current = navigator
        guard current != lastNavigator else { return }
        lastNavigator = current
        showNavigator()
    }

    /// Shows the map, while there is one, until `navigatorFadeDelay` passes without anything that shows it again.
    private func showNavigator() {
        guard navigator != nil else { return }
        navigatorFadeTimer?.invalidate()
        navigatorFadeTimer = Timer.scheduledTimer(withTimeInterval: Self.navigatorFadeDelay, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.fadeNavigator() }
        }
        guard !isNavigatorShown else { return }
        isNavigatorShown = true
        onNavigatorVisibilityChange?()
    }

    private func fadeNavigator() {
        // Not under a finger; the end of the drag starts the wait again.
        guard navigatorDrag == nil, isNavigatorShown else { return }
        isNavigatorShown = false
        onNavigatorVisibilityChange?()
    }

    /// A touch or click away from the map shows it again; where the faded map was, it reaches the remote window.
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let view = super.hitTest(point, with: event)
        if view != nil, event?.type == .touches, navigatorFrame?.contains(point) != true { showNavigator() }
        return view
    }

    /// Starts moving the visible part of the video (the map was touched); `moveView(by:)` counts from here.
    private func beginMovingView() {
        panStart = (offset, keyboardShift)
    }

    /// Moves the visible part of the video by `translation` canvas points from where `beginMovingView()` found it.
    /// Vertically the zoomed video moves first, then the keyboard shift.
    private func moveView(by translation: CGPoint) {
        guard let start = panStart else { return }
        var shift = start.shift + translation.y
        if usesZoomLayout {
            let total = start.offset.y + shift
            offset = CGPoint(x: start.offset.x + translation.x, y: total)
            keyboardShift = 0
            applyZoom()
            shift = total - offset.y
        }
        keyboardShift = min(max(shift, 0), maximumKeyboardShift)
        placeVideo()
        videoFrameChanged()
    }

    private func endMovingView() {
        panStart = nil
    }

    /// The part of the canvas that is not covered by the keyboard and the text bar.
    private var visibleArea: CGRect {
        CGRect(x: 0, y: 0, width: bounds.width, height: max(bounds.height - obscuredBottom, 1))
    }

    // MARK: Scrolling at the edges (I-35)

    /// How fast the view should move (canvas points per second) with the trackpad cursor at `position`: zero away from
    /// the edges, where all of the video is visible, and while the map is being dragged.
    func edgeScrollVelocity(for position: NormalizedPoint) -> CGVector {
        guard navigatorDrag == nil, bounds.width >= 1, bounds.height >= 1 else { return .zero }
        let cursor = videoView.convert(videoView.point(for: position), to: self)
        return EdgeAutoScroll.velocity(cursor: cursor, visibleArea: visibleArea, videoFrame: displayedVideoFrame)
    }

    /// `position` where the cursor is held inside the visible area: a cursor beyond its side stays on it, like a mouse
    /// at the edge of a screen, so that it is always in sight (and the view does not follow one that is not).
    func clampedToVisibleArea(_ position: NormalizedPoint) -> NormalizedPoint {
        let frame = displayedVideoFrame
        let area = visibleArea
        guard frame.width > 0, frame.height > 0, bounds.width >= 1, bounds.height >= 1 else { return position }
        let point = videoView.convert(videoView.point(for: position), to: self)
        let held = CGPoint(x: min(max(point.x, area.minX), area.maxX), y: min(max(point.y, area.minY), area.maxY))
        guard held != point else { return position }
        return NormalizedPoint(x: position.x + (held.x - point.x) / frame.width, y: position.y + (held.y - point.y) / frame.height)
    }

    /// Moves the visible part by `delta` canvas points, as far as the video allows. Returns how far the video moved
    /// the other way, as a share of its size: the cursor goes that far to stay where it is on the screen.
    func scrollViewForEdge(by delta: CGPoint) -> CGVector {
        let before = displayedVideoFrame
        beginMovingView()
        moveView(by: delta)
        endMovingView()
        let after = displayedVideoFrame
        guard after.width > 0, after.height > 0 else { return .zero }
        return CGVector(dx: (before.minX - after.minX) / after.width, dy: (before.minY - after.minY) / after.height)
    }

    /// Whether a point of this view is on the map.
    func isOverNavigator(_ point: CGPoint) -> Bool {
        isNavigatorShown && navigatorFrame?.contains(point) == true && navigator != nil
    }

    @objc private func navigatorPressed(_ recognizer: UILongPressGestureRecognizer) {
        let location = recognizer.location(in: self)
        switch recognizer.state {
        case .began:
            guard let navigator, let frame = navigatorFrame else { return }
            beginMovingView()
            // Touching outside the visible part moves it there first; the drag goes on from the finger.
            let local = CGPoint(x: location.x - frame.minX, y: location.y - frame.minY)
            let base = navigator.visibleFrame.contains(local) ? CGPoint.zero : navigator.translationCentering(local)
            navigatorDrag = (location, base, navigator)
            moveView(by: base)
        case .changed:
            guard let drag = navigatorDrag else { return }
            let moved = drag.navigator.canvasTranslation(CGSize(width: location.x - drag.start.x,
                                                                height: location.y - drag.start.y))
            moveView(by: CGPoint(x: drag.base.x + moved.x, y: drag.base.y + moved.y))
        default:
            navigatorDrag = nil
            endMovingView()
            showNavigator()
        }
    }

    // MARK: UIGestureRecognizerDelegate

    override func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        if gestureRecognizer === navigatorPress { return isOverNavigator(gestureRecognizer.location(in: self)) }
        guard gestureRecognizer === pinch else { return super.gestureRecognizerShouldBegin(gestureRecognizer) }
        return true
    }
}

extension RemoteCanvasView: UIDropInteractionDelegate {
    func dropInteraction(_ interaction: UIDropInteraction, canHandle session: any UIDropSession) -> Bool {
        canAcceptFileDrop?() == true && RemoteFileDrop.canHandle(session)
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidEnter session: any UIDropSession) {
        if canAcceptFileDrop?() == true && RemoteFileDrop.canHandle(session) {
            onDropTargetChange?(true)
        }
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidUpdate session: any UIDropSession) -> UIDropProposal {
        let accepts = canAcceptFileDrop?() == true && RemoteFileDrop.canHandle(session)
        return UIDropProposal(operation: accepts ? .copy : .cancel)
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidExit session: any UIDropSession) {
        onDropTargetChange?(false)
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidEnd session: any UIDropSession) {
        onDropTargetChange?(false)
    }

    func dropInteraction(_ interaction: UIDropInteraction, performDrop session: any UIDropSession) {
        onDropTargetChange?(false)
        guard canAcceptFileDrop?() == true else { return }
        let pointInVideo = convert(session.location(in: self), to: videoView)
        onDropFiles?(session.items, videoView.position(pointInVideo))
    }
}

/// Shows a remote window's video with the remote cursor over it, and sends the keys of a hardware keyboard while it
/// is first responder.
final class RemoteVideoView: UIView {
    let displayLayer = AVSampleBufferDisplayLayer()
    let keyboard = HardwareKeyboard()
    /// Size (or just aspect ratio) of the remote window. The video keeps this aspect, so positions are taken
    /// relative to the video, not to bars around it.
    var videoAspectSize: CGSize = .zero {
        didSet { setNeedsLayout() }
    }
    /// Whether keys should come here; taken up again when the view is back in a window.
    var wantsKeyboardFocus = false {
        didSet {
            if wantsKeyboardFocus {
                becomeFirstResponder()
                updateFocusSystem()
            } else if isFirstResponder {
                resignFirstResponder()
            }
        }
    }

    private let cursorLayer = CALayer()
    private var cursorHotSpot = CGPoint.zero
    private var cursorPosition: NormalizedPoint?
    /// The view the cursor is drawn on, above the window's buttons and its dialogs (`StageView`'s cursor layer, I-60);
    /// nil draws it on the video. Only while both are in the same window: a canvas off screen takes its cursor back.
    weak var cursorHost: UIView? {
        didSet { refreshCursor() }
    }

    init() {
        super.init(frame: .zero)
        backgroundColor = .black
        displayLayer.videoGravity = .resizeAspect
        layer.addSublayer(displayLayer)
        cursorLayer.anchorPoint = .zero
        cursorLayer.isHidden = true
        layer.addSublayer(cursorLayer)
        setCursorImage(Self.arrowImage(), size: CGSize(width: 12, height: 19), hotSpot: CGPoint(x: 1, y: 1))
        keyboard.keepsKeysOnDevice = { [weak self] in self?.keepsKeysOnDevice ?? false }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        displayLayer.frame = bounds
        placeCursor()
        CATransaction.commit()
    }

    /// Where `displayLayer` draws the video (`resizeAspect`), in this view's coordinates.
    var videoRect: CGRect {
        guard videoAspectSize.width > 0, videoAspectSize.height > 0 else { return bounds }
        return AVMakeRect(aspectRatio: videoAspectSize, insideRect: bounds)
    }

    /// The remote window position of a point in this view.
    func position(_ point: CGPoint) -> NormalizedPoint {
        let video = videoRect
        return CoordinateMapper.normalize(CGPoint(x: point.x - video.minX, y: point.y - video.minY), in: video.size,
                                          isFlipped: true)
    }

    /// The point in this view of a remote window position.
    func point(for position: NormalizedPoint) -> CGPoint {
        let video = videoRect
        return CGPoint(x: video.minX + position.x * video.width, y: video.minY + position.y * video.height)
    }

    // MARK: Cursor

    /// The server's cursor shape; until one arrives, an arrow.
    func setCursorImage(_ image: CGImage?, size: CGSize, hotSpot: CGPoint) {
        guard let image else { return }
        cursorLayer.contents = image
        cursorLayer.bounds = CGRect(origin: .zero, size: size)
        cursorHotSpot = hotSpot
        placeCursor()
    }

    /// Shows the cursor at a position, or hides it (nil). The video never contains the cursor.
    func setCursorPosition(_ position: NormalizedPoint?) {
        cursorPosition = position
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        placeCursor()
        CATransaction.commit()
    }

    /// Puts the cursor on its host's layer (or back on the video's) and where it is now: the video moved, or the host.
    func refreshCursor() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let host = cursorHost.flatMap { $0.window != nil && $0.window === window ? $0 : nil }
        let target = host?.layer ?? layer
        if cursorLayer.superlayer !== target {
            cursorLayer.removeFromSuperlayer()
            target.addSublayer(cursorLayer)
        }
        placeCursor()
        CATransaction.commit()
    }

    private func placeCursor() {
        guard let cursorPosition else {
            cursorLayer.isHidden = true
            return
        }
        // Remote points: the video view has the remote window's size in keep mode and is scaled with the zoom.
        let host = cursorLayer.superlayer === layer ? nil : cursorHost
        let shown = host.map { convert(videoRect, to: $0) } ?? videoRect
        let scale = videoAspectSize.width > 0 ? shown.width / videoAspectSize.width : 1
        let point = host.map { convert(point(for: cursorPosition), to: $0) } ?? point(for: cursorPosition)
        cursorLayer.setAffineTransform(CGAffineTransform(scaleX: scale, y: scale))
        cursorLayer.position = CGPoint(x: point.x - cursorHotSpot.x * scale, y: point.y - cursorHotSpot.y * scale)
        cursorLayer.isHidden = false
    }

    private static func arrowImage() -> CGImage? {
        let renderer = UIGraphicsImageRenderer(size: CGSize(width: 12, height: 19))
        return renderer.image { _ in
            let path = UIBezierPath()
            path.move(to: CGPoint(x: 1, y: 1))
            path.addLine(to: CGPoint(x: 1, y: 16))
            path.addLine(to: CGPoint(x: 4.5, y: 12.5))
            path.addLine(to: CGPoint(x: 7, y: 18))
            path.addLine(to: CGPoint(x: 9, y: 17))
            path.addLine(to: CGPoint(x: 6.5, y: 11.5))
            path.addLine(to: CGPoint(x: 11, y: 11.5))
            path.close()
            UIColor.black.setFill()
            path.fill()
            UIColor.white.setStroke()
            path.lineWidth = 1
            path.stroke()
        }.cgImage
    }

    // MARK: Keys

    override var canBecomeFirstResponder: Bool { true }

    // The focus system is a second owner of the keyboard (I-01, measured on an iPad 2026-11-16): while it has a focused
    // item, key presses go to that item. The server list under the stage kept a cell focused (`focusedItem` =
    // ListCollectionViewCell) although this view was the first responder, so the presses reached the window and
    // never this view; a focus update (or the Text → Keys round trip, which takes the focus into the text field and
    // away again) cured it. So this view can take the focus as well, and asks for a focus update whenever it claims
    // the keys; `RootHostingController.preferredFocusEnvironments` makes it the choice of that update.
    override var canBecomeFocused: Bool { true }

    /// Moves the focus system's focus to where the keys are wanted. Only the root controller's choice
    /// (`preferredFocusEnvironments`) decides where it goes: nothing here forces a particular item.
    private func updateFocusSystem() {
        guard let root = window?.rootViewController else { return }
        root.setNeedsFocusUpdate()
        root.updateFocusIfNeeded()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        refreshCursor()
        if window != nil, wantsKeyboardFocus {
            becomeFirstResponder()
            updateFocusSystem()
        }
    }

    @discardableResult
    override func resignFirstResponder() -> Bool {
        keyboard.releaseAll()
        return super.resignFirstResponder()
    }

    /// Whether `StageWindow` sends the hardware keys to the remote machine itself, before UIKit's key commands (the remote
    /// app's menu items in the menu bar) could take them: a key command whose item is shown disabled on a stale state
    /// swallowed the first ⌘C (I-41). Then the presses that reach this view were sent already.
    private var windowSendsKeys: Bool {
        (window as? StageWindow)?.sendsKeys(to: self) ?? false
    }

    /// The server's widgets are over the stage (G-102), or a sheet, a popover or an alert is (I-64): no key reaches the
    /// remote window behind them (I-62). Every press goes on to UIKit (Esc is the widgets' Close Widgets key command); what
    /// was held is let go (`HardwareKeyboard.releaseAll`, which sends nothing when nothing is held): at the widgets' coming,
    /// at the next repeat of a held key, and at any press meanwhile.
    private var keepsKeysOnDevice: Bool {
        guard let window = window as? StageWindow else { return false }
        return window.stage?.widgetOverlayHostKey != nil || window.isSomethingPresented
    }

    /// The presses go on to UIKit while the keys stay on this device; true when they did.
    private func passOnWhileKeysStayOnDevice() -> Bool {
        guard keepsKeysOnDevice else { return false }
        keyboard.releaseAll()
        return true
    }

    /// The presses of the responder chain that were not sent by the window: those that stay on this device.
    private func notSentByWindow(_ presses: Set<UIPress>) -> Set<UIPress> {
        presses.filter { !keyboard.canForward($0) }
    }

    /// Without the presses that the window gave to the text bar's field in text mode, out of an event with others in it.
    private func notHandedToTextField(_ presses: Set<UIPress>) -> Set<UIPress> {
        guard let window = window as? StageWindow else { return presses }
        return presses.filter { !window.isHandedToTextField($0) }
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let presses = notHandedToTextField(presses)
        if presses.isEmpty { return }
        if passOnWhileKeysStayOnDevice() {
            super.pressesBegan(presses, with: event)
            return
        }
        if windowSendsKeys {
            let rest = notSentByWindow(presses)
            if !rest.isEmpty { super.pressesBegan(rest, with: event) }
            return
        }
        let unhandled = keyboard.pressesBegan(presses)
        if !unhandled.isEmpty { super.pressesBegan(unhandled, with: event) }
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let presses = notHandedToTextField(presses)
        if presses.isEmpty { return }
        if passOnWhileKeysStayOnDevice() {
            super.pressesEnded(presses, with: event)
            return
        }
        if windowSendsKeys {
            let rest = notSentByWindow(presses)
            if !rest.isEmpty { super.pressesEnded(rest, with: event) }
            return
        }
        let unhandled = keyboard.pressesEnded(presses)
        if !unhandled.isEmpty { super.pressesEnded(unhandled, with: event) }
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let presses = notHandedToTextField(presses)
        if presses.isEmpty { return }
        if passOnWhileKeysStayOnDevice() {
            super.pressesCancelled(presses, with: event)
            return
        }
        if windowSendsKeys {
            let rest = notSentByWindow(presses)
            if !rest.isEmpty { super.pressesCancelled(rest, with: event) }
            return
        }
        let unhandled = keyboard.pressesEnded(presses)
        if !unhandled.isEmpty { super.pressesCancelled(unhandled, with: event) }
    }
}

#if DEBUG
@MainActor
private final class ViewProbePan: UIPanGestureRecognizer {
    var probeState: UIGestureRecognizer.State = .possible
    var probeTranslation = CGPoint.zero
    override var state: UIGestureRecognizer.State {
        get { probeState }
        set { probeState = newValue }
    }
    override func location(in view: UIView?) -> CGPoint { CGPoint(x: 100, y: 100) }
    override func translation(in view: UIView?) -> CGPoint { probeTranslation }
    override func velocity(in view: UIView?) -> CGPoint { .zero }
}

extension RemoteCanvasView {
    /// Exercises the zoom of the Fit layout and what two fingers do in each touch mode in the isolated demo
    /// (`-DMViewProbe`): zooming in and back out, two fingers moving the zoomed-in view in touch mode without scrolling the
    /// remote window, and scrolling it in trackpad mode.
    static func runViewProbe() async -> Bool {
        let canvas = RemoteCanvasView(sizeMode: .fit)
        canvas.frame = CGRect(x: 0, y: 0, width: 400, height: 300)
        let remote = CGSize(width: 400, height: 300)
        canvas.videoView.videoAspectSize = remote
        canvas.remoteSize = remote
        canvas.layoutIfNeeded()
        defer { withExtendedLifetime(canvas) {} }
        var events: [InputEvent] = []
        canvas.onInput = { events.append($0) }
        let pan = ViewProbePan()
        canvas.addGestureRecognizer(pan)
        func scrolls() -> Int { events.filter { if case .scroll = $0 { true } else { false } }.count }
        func twoFingers(moving dy: CGFloat) {
            pan.probeState = .began
            pan.probeTranslation = .zero
            canvas.probeTwoFingersScrolled(pan)
            pan.probeState = .changed
            pan.probeTranslation = CGPoint(x: 0, y: dy)
            canvas.probeTwoFingersScrolled(pan)
            pan.probeState = .ended
            canvas.probeTwoFingersScrolled(pan)
        }

        // 1. Fit shows the whole window, and cannot be reset.
        guard canvas.displayedVideoFrame == canvas.bounds, !canvas.canResetZoom else { return false }
        // 2. Two fingers have nothing to move and nothing to scroll in touch mode while the whole window shows.
        canvas.touchMode = .oneFingerScroll
        twoFingers(moving: -80)
        guard canvas.displayedVideoFrame == canvas.bounds, scrolls() == 0 else { return false }
        // 3. Zoomed in (as by pinching), Fit places the video by zoom and offset and can be reset.
        canvas.probeShowTopLeft(zoom: 2)
        let zoomed = canvas.displayedVideoFrame
        guard abs(zoomed.width - 800) < 1, abs(zoomed.minX) < 1, abs(zoomed.minY) < 1, canvas.canResetZoom else { return false }
        // 4. Touch mode: two fingers moving up show what is further down; the remote window does not scroll.
        twoFingers(moving: -80)
        guard abs(canvas.displayedVideoFrame.minY + 80) < 1, scrolls() == 0 else { return false }
        // 5. Trackpad mode: the same movement scrolls the remote window and leaves the view where it is.
        canvas.touchMode = .trackpad
        let before = canvas.displayedVideoFrame
        twoFingers(moving: -80)
        guard scrolls() > 0, canvas.displayedVideoFrame == before else { return false }
        // 6. The whole window shows again, in the plain Fit layout.
        canvas.resetZoom()
        return canvas.displayedVideoFrame == canvas.bounds && !canvas.canResetZoom
    }
}
#endif
