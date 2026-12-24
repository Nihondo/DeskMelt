package com.dmng.deskmelt.android

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalDensity
import kotlinx.coroutines.delay
import uniffi.dm_android.FeedbackEnding
import uniffi.dm_android.FeedbackPhase
import uniffi.dm_android.FeedbackStep
import uniffi.dm_android.feedbackEnding
import uniffi.dm_android.feedbackPhaseAfter

/** How long a finger rests before the ring starts to fill up: a tap or a scroll never shows it. */
const val FEEDBACK_DELAY_MILLIS = 200L

/**
 * The ring around the finger (the cursor, in trackpad mode) that shows when a touch changes what it does (iOS's
 * `PointerFeedbackView`, with `PointerFeedbackState`'s phases): it fills up while the finger rests and may become a long
 * press, closes with a pulse when it did, stays while lifting would right-click, turns heavy while the button is held,
 * and leaves differently for a right click and for the end of a drag. Positions are the stage's pixels. The phases change
 * in Rust (`pointer_feedback`, the iPad's `PointerFeedbackState`, P-pointer-feedback-state); this holds the Compose state.
 */
class StageFeedback {
    var phase by mutableStateOf(FeedbackPhase.IDLE)
        private set
    var x by mutableFloatStateOf(0f)
        private set
    var y by mutableFloatStateOf(0f)
        private set

    /** Counts touches that began, which restarts the ring's filling. */
    var touches by mutableIntStateOf(0)
        private set

    /** Counts long presses (the pulse) and endings (how the ring leaves). */
    var armings by mutableIntStateOf(0)
        private set
    var endings by mutableIntStateOf(0)
        private set
    /** How the last touch ended; null while none has since a touch began. */
    var lastEnding by mutableStateOf<FeedbackEnding?>(null)
        private set

    private fun place(at: Offset) {
        x = at.x
        y = at.y
    }

    /** A finger went down at [at]. */
    fun begin(at: Offset) {
        place(at)
        phase = feedbackPhaseAfter(phase, FeedbackStep.TOUCH_STARTED)
        lastEnding = null
        touches++
    }

    /**
     * The long press happened (the ring may not have been started: a touch that began over something else). The ring
     * pulses when it closes, once: a long press that is already there, or a drag, stays as it is.
     */
    fun armed(at: Offset) {
        val before = phase
        val after = feedbackPhaseAfter(before, FeedbackStep.LONG_PRESS_RECOGNIZED)
        if (after == before) return
        place(at)
        phase = after
        armings++
    }

    /** The button went down: after a long press and a move, or after a tap and a drag in trackpad mode. */
    fun dragging(at: Offset) {
        place(at)
        phase = feedbackPhaseAfter(phase, FeedbackStep.DRAG_STARTED)
    }

    /** Follows the finger or the cursor while the ring is closed or heavy. */
    fun move(to: Offset) {
        if (phase == FeedbackPhase.ARMED || phase == FeedbackPhase.DRAGGING) place(to)
    }

    /** The finger moved on to scroll, or a second finger came: it is not a long press. */
    fun cancelProgress() {
        phase = feedbackPhaseAfter(phase, FeedbackStep.TOUCH_MOVED_ON)
    }

    /** The finger lifted: a right click spreads out, the end of a drag shrinks, anything else just goes. */
    fun finish() {
        val before = phase
        phase = FeedbackPhase.IDLE
        // A ring that shows nothing has nothing to take away (and must not cut short the last one's leaving).
        if (before == FeedbackPhase.IDLE) return
        lastEnding = feedbackEnding(before)
        endings++
    }
}

private val RING_RADIUS_DP = 32f

/**
 * How much of the ring a resting finger shows (0…1, 0 = none). [fill] counts only once it belongs to the current touch
 * ([fillTouch] == [touches]): until the effect that restarts the filling has run, it still holds the last touch's value,
 * which drew a full ring for one frame at the start of every tap.
 */
internal fun progressToDraw(phase: FeedbackPhase, fillTouch: Int, touches: Int, fill: Float): Float =
    if (phase == FeedbackPhase.PROGRESSING && fillTouch == touches) fill else 0f

/** Draws [feedback] over the stage; it takes no touch. [longPressMillis] is when the finger becomes a long press. */
@Composable
fun PointerFeedbackRing(feedback: StageFeedback, longPressMillis: Long, modifier: Modifier = Modifier) {
    val density = LocalDensity.current.density
    val fill = remember { Animatable(0f) }
    var fillTouch by remember { mutableIntStateOf(0) }
    val pulse = remember { Animatable(1f) }
    val leave = remember { Animatable(1f) }
    val isProgressing = feedback.phase == FeedbackPhase.PROGRESSING
    // Restarts with each touch, and empties when the touch stops resting (lifted, scrolled, became a long press).
    LaunchedEffect(feedback.touches, isProgressing) {
        fill.snapTo(0f)
        fillTouch = feedback.touches
        if (!isProgressing) return@LaunchedEffect
        delay(FEEDBACK_DELAY_MILLIS)
        fill.animateTo(1f, tween((longPressMillis - FEEDBACK_DELAY_MILLIS).coerceAtLeast(50L).toInt(), easing = LinearEasing))
    }
    LaunchedEffect(feedback.armings) {
        if (feedback.armings == 0) return@LaunchedEffect
        pulse.snapTo(1f)
        pulse.animateTo(1.3f, tween(100))
        pulse.animateTo(1f, tween(150))
    }
    LaunchedEffect(feedback.endings) {
        if (feedback.endings == 0) return@LaunchedEffect
        leave.snapTo(0f)
        leave.animateTo(1f, tween(250))
    }
    Canvas(modifier.fillMaxSize()) {
        val center = Offset(feedback.x, feedback.y)
        val radius = RING_RADIUS_DP * density
        val thin = 3f * density
        fun ring(scale: Float, width: Float, alpha: Float, sweep: Float = 360f) {
            val r = radius * scale
            val topLeft = center - Offset(r, r)
            for ((color, extra) in listOf(Color.Black.copy(alpha = 0.45f * alpha) to 2f * density, Color.White.copy(alpha = alpha) to 0f)) {
                drawArc(
                    color = color,
                    startAngle = -90f,
                    sweepAngle = sweep,
                    useCenter = false,
                    topLeft = topLeft,
                    size = Size(r * 2, r * 2),
                    style = Stroke(width = width + extra, cap = StrokeCap.Round),
                )
            }
        }
        when (feedback.phase) {
            FeedbackPhase.PROGRESSING -> progressToDraw(feedback.phase, fillTouch, feedback.touches, fill.value).let { if (it > 0f) ring(1f, thin, 1f, 360f * it) }
            FeedbackPhase.ARMED -> ring(pulse.value, thin, 1f)
            FeedbackPhase.DRAGGING -> ring(1f, 6f * density, 1f)
            FeedbackPhase.IDLE -> if (leave.value < 1f) {
                when (feedback.lastEnding) {
                    FeedbackEnding.RIGHT_CLICK -> ring(1f + 0.7f * leave.value, thin, 1f - leave.value)
                    FeedbackEnding.DRAG_ENDED -> ring(1f - 0.4f * leave.value, 6f * density, 1f - leave.value)
                    FeedbackEnding.CANCELLED, null -> Unit
                }
            }
        }
    }
}
