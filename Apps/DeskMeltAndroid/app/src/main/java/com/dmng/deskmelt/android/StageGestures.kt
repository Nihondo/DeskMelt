package com.dmng.deskmelt.android

import android.os.SystemClock
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.PointerKeyboardModifiers
import androidx.compose.ui.input.pointer.isAltPressed
import androidx.compose.ui.input.pointer.isCapsLockOn
import androidx.compose.ui.input.pointer.isCtrlPressed
import androidx.compose.ui.input.pointer.isMetaPressed
import androidx.compose.ui.input.pointer.isShiftPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.dm_android.ClickCounter
import uniffi.dm_android.StageButton
import uniffi.dm_android.StageInput
import uniffi.dm_android.startScrollGlide

/** After a tap, a drag starting this soon holds the button down (trackpad mode), as with tap to click on a Mac. */
private const val TAP_DRAG_MILLIS = 500L

/**
 * How long a finger rests before it is a long press (right click, or a drag by moving on) unless the settings say
 * otherwise ("Long Press Time", the iPad's `longPressDuration`, I-36); the ring around the finger fills up in this time.
 */
const val DEFAULT_LONG_PRESS_MILLIS = 500L

/** A tap that ends this soon after a finger stopped a glide is not a click. */
private const val GLIDE_STOP_TAP_MILLIS = 400L

/**
 * How far (dp) a finger moves after a long press before it drags instead of right-clicking: wide enough that the finger
 * shifting a little while it waits does not turn a right click into a drag.
 */
private const val LONG_PRESS_DRAG_DP = 16f

/** CGEvent's scroll phase values (what `StageInput.Scroll` carries) and momentum phases. */
private const val SCROLL_BEGAN = 1L
private const val SCROLL_CHANGED = 2L
private const val SCROLL_ENDED = 4L
private const val MOMENTUM_BEGAN = 1L
private const val MOMENTUM_CONTINUED = 2L
private const val MOMENTUM_ENDED = 3L

/** What two fingers spreading or pinching do to the stage (the video zooms, in fit mode too). */
interface StagePinch {
    fun isEnabled(): Boolean
    fun begin(xDp: Double, yDp: Double)
    fun update(scale: Double, xDp: Double, yDp: Double)
    fun end()
}

/**
 * Trackpad mode (I-35): while the video is zoomed in or behind the keyboard, a cursor in the band along the edge of the
 * visible area scrolls the view (the video moves under the cursor, which keeps its place on the screen). Sizes are dp.
 */
interface StageEdges {
    /** How fast the view should move (dp per second) with the cursor at `x`, `y` (0…1). */
    fun velocity(x: Double, y: Double): uniffi.dm_android.Pair

    /** The cursor held inside the visible area (a cursor out of sight would be carried to the end of the video). */
    fun held(x: Double, y: Double): uniffi.dm_android.Pair

    /** Moves the view by `dx`, `dy` dp; returns how far the video went the other way as a share of its size. */
    fun scroll(dx: Double, dy: Double): uniffi.dm_android.Pair
}

private enum class Phase { Pending, LongPressed, Dragging, Moving, Scrolling, ThreeFinger, Done }

/** How far (dp) three fingers go up, more than sideways, to bring up the server's widgets (A-66; the iPad's 60 pt). */
private const val THREE_FINGER_SWIPE_DP = 60f

/** `KeyEvent.META_*` bits of the modifier keys that a pointer event says are held. */
private fun PointerKeyboardModifiers.metaState(): Int =
    (if (isShiftPressed) 0x1 else 0) or (if (isAltPressed) 0x2 else 0) or (if (isCtrlPressed) 0x1000 else 0) or
        (if (isMetaPressed) 0x10000 else 0) or (if (isCapsLockOn) 0x100000 else 0)

/** The pointer input with the keyboard's modifier keys on it (the inputs that are not pointer events stay as they are). */
private fun StageInput.withMetaState(metaState: Int): StageInput = when (this) {
    is StageInput.MouseMove -> copy(metaState = metaState)
    is StageInput.MouseDown -> copy(metaState = metaState)
    is StageInput.MouseUp -> copy(metaState = metaState)
    is StageInput.MouseDrag -> copy(metaState = metaState)
    is StageInput.Scroll -> copy(metaState = metaState)
    else -> this
}

/**
 * Fingers on the stage as the remote window's mouse input, by the touch mode (`RemotePointerInput` on iOS):
 *  - touch: the finger points where it is. A tap clicks there (two quick taps double-click), moving one finger scrolls (and
 *    glides on after the lift), holding still (the ring around the finger fills up, [feedback]) then lifting right-clicks
 *    and moving on drags from where it was pressed. Two fingers move the zoomed-in view and send nothing to the window;
 *  - trackpad: the finger moves a cursor ([cursor], faster movement goes further), a tap clicks at the cursor, a drag soon
 *    after a tap, or a long press then a move, holds the button (lifting a long press in place right-clicks), two fingers
 *    scroll at the cursor.
 * Two fingers tapping right-click in both. Scrolling glides on after the fingers lift as momentum events.
 * Three fingers end what the touch was doing and send nothing more until every finger is up; if they went up, the server's
 * widgets come ([onThreeFingerSwipeUp], A-66).
 * Positions go out as 0…1 of the window's picture (`layout().content`), clamped to the window by the Rust side.
 *
 * Pointer events a child consumed (the toolbar's buttons) are not seen here.
 */
fun Modifier.stageGestures(
    touchMode: () -> TouchMode,
    layout: () -> StageLayout,
    cursor: StageCursor,
    pinch: StagePinch,
    edges: StageEdges,
    feedback: StageFeedback,
    currentLongPressMillis: () -> Long = { DEFAULT_LONG_PRESS_MILLIS },
    onThreeFingerSwipeUp: () -> Unit = {},
    /** The buttons beside the trackpad in the lower half of the stage (A-75), when the fingers are on that one. */
    deck: DeckPointer? = null,
    onLongPress: () -> Unit,
    onInput: (StageInput) -> Unit,
): Modifier = pointerInput(cursor, pinch, edges, feedback, deck) {
  coroutineScope {
    val clicks = ClickCounter()
    var glide: Job? = null
    var glideStoppedAt = Long.MIN_VALUE / 2
    var lastTapAt = Long.MIN_VALUE / 2
    var edgeJob: Job? = null
    val scope = this
    // The modifier keys a hardware keyboard holds go out with every pointer event (A-26); the last event says which.
    var metaState = 0
    fun emit(input: StageInput) = onInput(input.withMetaState(metaState or (deck?.metaState?.invoke() ?: 0)))

    /** Scroll events after the fingers lifted: the glide of [vx], [vy] (points per second) at the normalized place. */
    fun startGlide(vx: Double, vy: Double, x: Double, y: Double) {
        val motion = startScrollGlide(vx, vy) ?: return
        glide = scope.launch {
            var isStarted = false
            var remainder = Offset.Zero
            var lastFrame = 0L
            try {
                while (true) {
                    val frame = withFrameNanos { it }
                    val elapsed = if (lastFrame == 0L) 1.0 / 60 else (frame - lastFrame) / 1e9
                    lastFrame = frame
                    val step = motion.step(elapsed)
                    val dx = step.dx + remainder.x
                    val dy = step.dy + remainder.y
                    val whole = Offset(dx.toInt().toFloat(), dy.toInt().toFloat())
                    remainder = Offset(dx.toFloat(), dy.toFloat()) - whole
                    emit(
                        StageInput.Scroll(
                            x, y, whole.x.toInt(), whole.y.toInt(), 0L,
                            if (isStarted) MOMENTUM_CONTINUED else MOMENTUM_BEGAN,
                        ),
                    )
                    isStarted = true
                    if (step.isFinished) break
                }
            } finally {
                // A glide that began is ended for the server, also when a finger stops it.
                if (isStarted) emit(StageInput.Scroll(x, y, 0, 0, 0L, MOMENTUM_ENDED))
            }
        }
    }

    awaitEachGesture {
        val first = awaitFirstDown()
        metaState = currentEvent.keyboardModifiers.metaState()
        val mode = touchMode()
        // The picture may move while the fingers are down (a pinch zooms it): read where it is again at every event.
        var stage = layout()
        var picture = stage.content
        var width = picture.width.toFloat().coerceAtLeast(1f)
        var height = picture.height.toFloat().coerceAtLeast(1f)
        fun refreshLayout() {
            stage = layout()
            picture = stage.content
            width = picture.width.toFloat().coerceAtLeast(1f)
            height = picture.height.toFloat().coerceAtLeast(1f)
        }
        fun nx(position: Offset) = ((position.x - picture.left) / width).toDouble()
        fun ny(position: Offset) = ((position.y - picture.top) / height).toDouble()
        val slop = viewConfiguration.touchSlop
        // Read when the finger goes down, so that a change in the settings applies to the next touch.
        val longPressMillis = currentLongPressMillis()
        val longPressDragPx = LONG_PRESS_DRAG_DP * stage.density
        val start = first.position
        val startedAt = first.uptimeMillis
        // Touch mode: a finger that comes down on the black bars beside the picture is not on the window, so it clicks and
        // scrolls nothing (A-26, as on iOS). A second finger can still join it to move and zoom the view.
        val isOutsidePicture = mode == TouchMode.Touch &&
            !isInsidePicture(start.x, start.y, picture.left, picture.top, picture.width, picture.height)

        /** Where the ring goes: around the finger, or around the trackpad's cursor. */
        fun ringPoint(finger: Offset) =
            if (mode == TouchMode.Trackpad) Offset(picture.left + (cursor.x * width).toFloat(), picture.top + (cursor.y * height).toFloat()) else finger

        // A finger that comes down on a gliding scroll stops it, and the tap that ends that touch is not a click.
        val stoppedGlide = glide?.takeIf { it.isActive }
        stoppedGlide?.let {
            it.cancel()
            glideStoppedAt = SystemClock.uptimeMillis()
        }
        if (stoppedGlide == null && !isOutsidePicture) feedback.begin(ringPoint(start))

        var phase = if (isOutsidePicture) Phase.Done else Phase.Pending
        var position = start
        var holdsButton = false
        // A button beside the trackpad is held, or was pressed since this finger came down: the finger only moves the cursor
        // (and drags with that button), and neither taps nor long-presses.
        fun isDeckButtonUsed() = deck != null && (deck.button != null || deck.pressedAt >= startedAt)
        fun holdButton(isHeld: Boolean) {
            holdsButton = isHeld
            deck?.isGestureHolding = isHeld
        }
        // Scrolling.
        var isTwoFinger = false
        var scrollOrigin = start
        var centroid = start
        var isScrollSlopPassed = false
        var hasScrollBegun = false
        var scrollRemainder = Offset.Zero
        var scrollX = nx(start)
        var scrollY = ny(start)
        var twoFingerStartedAt = 0L
        var fingerCount = 1
        var tracker = VelocityTracker()
        var previous = start
        // Two fingers: how far apart they were when the pinch could begin, and whether it has begun.
        var pinchStartDistance = 0f
        var pinchBaseDistance = 0f
        var isPinching = false
        var wasPinchGesture = false
        // Three fingers: where they were when the third came down, and where they were last while three were down.
        var threeFingerStart = Offset.Zero
        var threeFingerLast = Offset.Zero

        fun endPinch() {
            if (isPinching) pinch.end()
            isPinching = false
        }

        fun centroidOf(changes: List<PointerInputChange>) =
            changes.fold(Offset.Zero) { sum, change -> sum + change.position } / changes.size.toFloat()

        fun click(button: StageButton, x: Double, y: Double) {
            val count = if (button == StageButton.LEFT) {
                clicks.click(x * stage.contentWidthDp, y * stage.contentHeightDp, SystemClock.uptimeMillis())
            } else {
                1L
            }
            emit(StageInput.MouseMove(x, y))
            emit(StageInput.MouseDown(button, x, y, count))
            emit(StageInput.MouseUp(button, x, y, count))
        }

        fun releaseButton(x: Double, y: Double) {
            emit(StageInput.MouseUp(StageButton.LEFT, x, y, 1L))
        }

        fun scrollMove(now: Offset) {
            if (!isScrollSlopPassed) {
                if ((now - scrollOrigin).getDistance() <= slop) return
                isScrollSlopPassed = true
            }
            if (isTwoFinger && mode == TouchMode.Touch) {
                // In touch mode one finger scrolls the window, so two fingers move the zoomed-in view: the picture follows
                // them. Nothing goes to the window, and with the whole window in sight there is nothing to move.
                val delta = (now - centroid) / stage.density
                centroid = now
                edges.scroll(-delta.x.toDouble(), -delta.y.toDouble())
                return
            }
            // Pixels of finger travel as the remote's points; down is positive, as on a Mac with natural scrolling.
            scrollRemainder += (now - centroid) * stage.remotePointsPerPixel.toFloat()
            centroid = now
            val dx = scrollRemainder.x.toInt()
            val dy = scrollRemainder.y.toInt()
            if (dx != 0 || dy != 0) {
                scrollRemainder -= Offset(dx.toFloat(), dy.toFloat())
                val scrollPhase = if (hasScrollBegun) SCROLL_CHANGED else SCROLL_BEGAN
                hasScrollBegun = true
                emit(StageInput.Scroll(scrollX, scrollY, dx, dy, scrollPhase, 0L))
            }
        }

        fun beginScroll(origin: Offset, twoFingers: Boolean) {
            phase = Phase.Scrolling
            isTwoFinger = twoFingers
            scrollOrigin = origin
            centroid = origin
            isScrollSlopPassed = false
            hasScrollBegun = false
            scrollRemainder = Offset.Zero
            tracker = VelocityTracker()
            scrollX = if (mode == TouchMode.Trackpad) cursor.x else nx(origin)
            scrollY = if (mode == TouchMode.Trackpad) cursor.y else ny(origin)
        }

        /** The fingers are up (or one of two is): a tap of two fingers right-clicks, a scroll ends and glides on. */
        fun finishScroll() {
            endPinch()
            val elapsed = SystemClock.uptimeMillis() - twoFingerStartedAt
            if (hasScrollBegun) {
                // A finger can be lifted and replaced after a pinch, starting another scroll before all fingers lift.
                // Its end must still reach the window, even though the pinch suppresses a click and momentum.
                emit(StageInput.Scroll(scrollX, scrollY, 0, 0, SCROLL_ENDED, 0L))
                hasScrollBegun = false
                if (!wasPinchGesture) {
                    val velocity = tracker.calculateVelocity()
                    startGlide(
                        velocity.x * stage.remotePointsPerPixel, velocity.y * stage.remotePointsPerPixel, scrollX, scrollY,
                    )
                }
            } else if (!wasPinchGesture && isTwoFinger && !isScrollSlopPassed && elapsed <= longPressMillis) {
                if (glideStoppedAt + GLIDE_STOP_TAP_MILLIS < SystemClock.uptimeMillis() && deck?.button == null) click(StageButton.RIGHT, scrollX, scrollY)
            }
            phase = Phase.Done
        }

        fun sendCursor() {
            feedback.move(ringPoint(position))
            val button = deck?.button ?: StageButton.LEFT.takeIf { holdsButton }
            emit(if (button != null) StageInput.MouseDrag(button, cursor.x, cursor.y) else StageInput.MouseMove(cursor.x, cursor.y))
        }

        /** Scrolls the view while the cursor rests in the band at the edge (until it leaves it, or the finger lifts). */
        fun updateEdgeScroll() {
            val velocity = edges.velocity(cursor.x, cursor.y)
            if (velocity.x == 0.0 && velocity.y == 0.0) {
                edgeJob?.cancel()
                return
            }
            if (edgeJob?.isActive == true) return
            edgeJob = scope.launch {
                var lastFrame = 0L
                while (true) {
                    val frame = withFrameNanos { it }
                    // A stall of a few frames must not make the view jump.
                    val elapsed = if (lastFrame == 0L) 1.0 / 60 else ((frame - lastFrame) / 1e9).coerceAtMost(0.1)
                    lastFrame = frame
                    val speed = edges.velocity(cursor.x, cursor.y)
                    if (speed.x == 0.0 && speed.y == 0.0) break
                    val shift = edges.scroll(speed.x * elapsed, speed.y * elapsed)
                    // The cursor stays where it is on the screen, which is further on in the video.
                    cursor.translate(shift.x, shift.y)
                    sendCursor()
                }
            }
        }

        fun moveCursor(now: Offset) {
            val delta = (now - previous) / stage.density
            previous = now
            cursor.moveBy(delta.x.toDouble(), delta.y.toDouble(), stage.contentWidthDp, stage.contentHeightDp)
            val held = edges.held(cursor.x, cursor.y)
            cursor.translate(held.x - cursor.x, held.y - cursor.y)
            sendCursor()
            updateEdgeScroll()
        }

        try {
            while (true) {
                val event = if (phase == Phase.Pending) {
                    val remaining = longPressMillis - (SystemClock.uptimeMillis() - startedAt)
                    withTimeoutOrNull(remaining.coerceIn(1L, longPressMillis)) { awaitPointerEvent() }
                } else {
                    awaitPointerEvent()
                }
                if (event == null && isDeckButtonUsed()) {
                    feedback.cancelProgress()
                    phase = Phase.Moving
                    previous = position
                    continue
                }
                if (event == null) {
                    // Held still long enough: lifting here right-clicks, moving on drags from here.
                    phase = Phase.LongPressed
                    onLongPress()
                    feedback.armed(ringPoint(start))
                    continue
                }
                val pressed = event.changes.filter { it.pressed }
                metaState = event.keyboardModifiers.metaState()
                event.changes.forEach { it.consume() }
                refreshLayout()

                if (phase != Phase.ThreeFinger && pressed.size >= 3) {
                    // A third finger: what the touch was doing ends once, and nothing more goes out until all are up (the
                    // edge's scrolling too, which would go on moving the remote pointer).
                    feedback.cancelProgress()
                    edgeJob?.cancel()
                    if (phase == Phase.Dragging) releaseButton(nx(position), ny(position))
                    if (holdsButton) {
                        releaseButton(cursor.x, cursor.y)
                        holdButton(false)
                    }
                    if (phase == Phase.Scrolling && hasScrollBegun) {
                        emit(StageInput.Scroll(scrollX, scrollY, 0, 0, SCROLL_ENDED, 0L))
                        hasScrollBegun = false
                    }
                    endPinch()
                    phase = Phase.ThreeFinger
                    threeFingerStart = centroidOf(pressed)
                    threeFingerLast = threeFingerStart
                }
                if (phase == Phase.ThreeFinger) {
                    if (pressed.size >= 3) threeFingerLast = centroidOf(pressed)
                    if (pressed.isNotEmpty()) continue
                    val travel = threeFingerLast - threeFingerStart
                    if (-travel.y > THREE_FINGER_SWIPE_DP * stage.density && kotlin.math.abs(travel.y) > kotlin.math.abs(travel.x)) {
                        onThreeFingerSwipeUp()
                    }
                    phase = Phase.Done
                    feedback.finish()
                    break
                }

                if (pressed.size >= 2) {
                    feedback.cancelProgress()
                    edgeJob?.cancel()
                    if (phase == Phase.Dragging) releaseButton(nx(position), ny(position))
                    if (holdsButton) {
                        releaseButton(cursor.x, cursor.y)
                        holdButton(false)
                    }
                    val now = centroidOf(pressed)
                    if (phase != Phase.Scrolling || fingerCount != pressed.size) {
                        // Two fingers (or another number of them) begin the scroll from where they are.
                        val wasScrolling = phase == Phase.Scrolling && hasScrollBegun
                        if (!wasScrolling) {
                            beginScroll(now, twoFingers = true)
                            twoFingerStartedAt = SystemClock.uptimeMillis()
                        } else {
                            centroid = now
                            isTwoFinger = true
                        }
                        fingerCount = pressed.size
                        endPinch()
                        pinchStartDistance = (pressed[0].position - pressed[1].position).getDistance()
                    }
                    if (pinch.isEnabled()) {
                        val distance = (pressed[0].position - pressed[1].position).getDistance()
                        if (!isPinching && kotlin.math.abs(distance - pinchStartDistance) > slop * 2) {
                            if (hasScrollBegun) {
                                emit(StageInput.Scroll(scrollX, scrollY, 0, 0, SCROLL_ENDED, 0L))
                                hasScrollBegun = false
                            }
                            isScrollSlopPassed = true
                            isPinching = true
                            wasPinchGesture = true
                            pinchBaseDistance = distance
                            pinch.begin((now.x / stage.density).toDouble(), (now.y / stage.density).toDouble())
                        }
                        if (isPinching && pinchBaseDistance > 0f) {
                            pinch.update(
                                (distance / pinchBaseDistance).toDouble(), (now.x / stage.density).toDouble(), (now.y / stage.density).toDouble(),
                            )
                        }
                    }
                    if (!isPinching) {
                        tracker.addPosition(pressed.first().uptimeMillis, now)
                        scrollMove(now)
                    }
                    continue
                }
                fingerCount = pressed.size.coerceAtLeast(1)

                if (pressed.isEmpty()) {
                    // The last finger is up.
                    val last = event.changes.firstOrNull()
                    val at = last?.uptimeMillis ?: startedAt
                    when (phase) {
                        Phase.Pending -> if (at - startedAt <= longPressMillis) {
                            val isGlideStop = SystemClock.uptimeMillis() - glideStoppedAt < GLIDE_STOP_TAP_MILLIS
                            if (!isGlideStop && deck?.button == null) {
                                if (mode == TouchMode.Trackpad) {
                                    click(StageButton.LEFT, cursor.x, cursor.y)
                                    lastTapAt = at
                                } else {
                                    click(StageButton.LEFT, nx(start), ny(start))
                                }
                            }
                        }
                        Phase.LongPressed ->
                            if (isDeckButtonUsed()) Unit else if (mode == TouchMode.Trackpad) click(StageButton.RIGHT, cursor.x, cursor.y) else click(StageButton.RIGHT, nx(start), ny(start))
                        Phase.Dragging -> releaseButton(nx(position), ny(position))
                        Phase.Moving -> if (holdsButton) releaseButton(cursor.x, cursor.y)
                        Phase.Scrolling -> {
                            last?.let { tracker.addPosition(it.uptimeMillis, it.position) }
                            finishScroll()
                        }
                        Phase.ThreeFinger, Phase.Done -> Unit
                    }
                    holdButton(false)
                    phase = Phase.Done
                    feedback.finish()
                    break
                }

                // One finger down.
                val change = pressed.first()
                position = change.position
                if (phase == Phase.Scrolling && isTwoFinger) {
                    // One finger is left after a two finger scroll: it ends here and glides on; nothing more until all are up.
                    tracker.addPosition(change.uptimeMillis, change.position)
                    finishScroll()
                    continue
                }
                when (phase) {
                    Phase.Pending -> if ((position - start).getDistance() > slop) {
                        when (mode) {
                            TouchMode.Touch -> {
                                feedback.cancelProgress()
                                beginScroll(start, twoFingers = false)
                                tracker.addPosition(startedAt, start)
                                tracker.addPosition(change.uptimeMillis, position)
                                scrollMove(position)
                            }
                            TouchMode.Trackpad -> {
                                phase = Phase.Moving
                                previous = start
                                holdButton(startedAt - lastTapAt <= TAP_DRAG_MILLIS && (deck == null || deck.button == null && deck.pressedAt < lastTapAt))
                                if (holdsButton) {
                                    emit(StageInput.MouseMove(cursor.x, cursor.y))
                                    emit(StageInput.MouseDown(StageButton.LEFT, cursor.x, cursor.y, 1L))
                                    feedback.dragging(ringPoint(position))
                                } else {
                                    feedback.cancelProgress()
                                }
                                moveCursor(position)
                            }
                        }
                    }
                    Phase.LongPressed -> if (isDeckButtonUsed()) {
                        phase = Phase.Moving
                        previous = position
                    } else if ((position - start).getDistance() > longPressDragPx) {
                        if (mode == TouchMode.Trackpad) {
                            // The button goes down at the cursor and the finger drags it, as after a tap.
                            phase = Phase.Moving
                            previous = start
                            holdButton(true)
                            emit(StageInput.MouseMove(cursor.x, cursor.y))
                            emit(StageInput.MouseDown(StageButton.LEFT, cursor.x, cursor.y, 1L))
                            feedback.dragging(ringPoint(position))
                            moveCursor(position)
                        } else {
                            phase = Phase.Dragging
                            emit(StageInput.MouseMove(nx(start), ny(start)))
                            emit(StageInput.MouseDown(StageButton.LEFT, nx(start), ny(start), 1L))
                            emit(StageInput.MouseDrag(StageButton.LEFT, nx(position), ny(position)))
                            feedback.dragging(position)
                        }
                    }
                    Phase.Dragging -> {
                        emit(StageInput.MouseDrag(StageButton.LEFT, nx(position), ny(position)))
                        feedback.move(position)
                    }
                    Phase.Moving -> moveCursor(position)
                    Phase.Scrolling -> {
                        tracker.addPosition(change.uptimeMillis, position)
                        scrollMove(position)
                    }
                    Phase.ThreeFinger, Phase.Done -> Unit
                }
            }
        } finally {
            // A window/mode change cancels this handler too. End input at the window that began it, without starting a glide.
            endPinch()
            if (phase == Phase.Dragging) releaseButton(nx(position), ny(position))
            if (holdsButton) releaseButton(cursor.x, cursor.y)
            deck?.isGestureHolding = false
            if (phase == Phase.Scrolling && hasScrollBegun) {
                emit(StageInput.Scroll(scrollX, scrollY, 0, 0, SCROLL_ENDED, 0L))
            }
            edgeJob?.cancel()
            feedback.finish()
        }
    }
  }
}
