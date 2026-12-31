package com.dmng.deskmelt.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathOperation
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.dm_android.ModifierCap
import uniffi.dm_android.ScreenKey
import uniffi.dm_android.ScreenKeyRole
import uniffi.dm_android.ScreenKeyboardLayout
import uniffi.dm_android.screenKeyboardHoldMillis
import uniffi.dm_android.screenKeyboardRowCount
import uniffi.dm_android.screenKeyboardUnitsWide

private const val KEY_REPEAT_DELAY_MILLIS = 500L
private const val KEY_REPEAT_INTERVAL_MILLIS = 35L

/** The space bar's HID usage: a white key like the letters. */
private const val SPACE_USAGE = 0x2C

private val ScreenKey.isModifier: Boolean
    get() = when (role) {
        ScreenKeyRole.CONTROL, ScreenKeyRole.OPTION, ScreenKeyRole.SHIFT, ScreenKeyRole.COMMAND, ScreenKeyRole.WINDOWS_KEY -> true
        else -> false
    }

/**
 * The keys under the fingers (the iPad's `ScreenKeyboardView` and `ScreenKeyboard`): each is pressed for as long as a finger is
 * on it, with as many fingers as there are. fn turns the number row into F1 … F12 while it is held, or for the next key when it
 * is tapped. The rules of the modifiers are Rust's (`OnScreenKeyboardInput`); the clocks of the repeats and of a modifier held
 * by itself are here.
 */
private class PressedKeys(private val model: ClientViewModel, private val layout: ScreenKeyboardLayout, private val scope: CoroutineScope) {
    private class Press(val key: ScreenKey, val isFunctionOn: Boolean)

    /** By finger. */
    private val presses = mutableMapOf<Long, Press>()

    /** The usages of the keys that are drawn as pressed. */
    val down = mutableStateMapOf<Int, Boolean>()
    var isFunctionHeld by mutableStateOf(false)
        private set
    var isFunctionLatched by mutableStateOf(false)
        private set
    private var isFunctionUsed = false
    private var repeatJob: Job? = null
    private var holdJob: Job? = null

    val isFunctionOn: Boolean get() = isFunctionHeld || isFunctionLatched

    /** Whether the key went down (no other finger has it). */
    fun press(finger: Long, key: ScreenKey): Boolean {
        if (down[key.usage] == true || !model.takesScreenKeys()) return false
        val press = Press(key, isFunctionOn)
        presses[finger] = press
        down[key.usage] = true
        if (key.role == ScreenKeyRole.FUNCTION) {
            isFunctionHeld = true
            isFunctionUsed = false
            return true
        }
        val repeats = model.screenKeyDown(layout, key.usage, press.isFunctionOn)
        if (key.isModifier) {
            holdJob?.cancel()
            holdJob = scope.launch {
                delay(screenKeyboardHoldMillis().toLong())
                model.screenKeysHold()
            }
        } else {
            repeatJob?.cancel()
            if (repeats) repeatJob = scope.launch {
                delay(KEY_REPEAT_DELAY_MILLIS)
                while (model.screenKeyRepeat()) delay(KEY_REPEAT_INTERVAL_MILLIS)
            }
            if (key.role != ScreenKeyRole.CAPS_LOCK) {
                isFunctionUsed = true
                isFunctionLatched = false
            }
        }
        return true
    }

    fun release(finger: Long, isCancelled: Boolean) {
        val press = presses.remove(finger) ?: return
        down.remove(press.key.usage)
        if (press.key.role == ScreenKeyRole.FUNCTION) {
            isFunctionHeld = false
            if (!isFunctionUsed && !isCancelled) isFunctionLatched = !isFunctionLatched
            return
        }
        if (!model.screenKeyUp(layout, press.key.usage, press.isFunctionOn, isCancelled)) repeatJob?.cancel()
    }

    fun releaseAll() {
        repeatJob?.cancel()
        holdJob?.cancel()
        presses.clear()
        down.clear()
        isFunctionHeld = false
        isFunctionLatched = false
        model.releaseScreenKeys()
    }
}

/** The keyboard in the lower half of the stage (A-75), as wide and as high as it is given. */
@Composable
fun ScreenKeyboard(model: ClientViewModel, layout: ScreenKeyboardLayout, modifier: Modifier = Modifier) {
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current
    val keys = remember(layout) { layout.keys() }
    val byUsage = remember(layout) { keys.associateBy { it.usage } }
    val pressed = remember(layout) { PressedKeys(model, layout, scope) }
    // The keyboard goes, or becomes another one: nothing stays pressed.
    DisposableEffect(pressed) { onDispose { pressed.releaseAll() } }
    // Another window of this app has the focus (a sheet, a menu, a dialog), or another app: a held key stops.
    val hasFocus = androidx.compose.ui.platform.LocalWindowInfo.current.isWindowFocused
    androidx.compose.runtime.LaunchedEffect(hasFocus) { if (!hasFocus) pressed.releaseAll() }
    // The server's widgets are over the stage: the fingers' keys are let go of, as a hardware keyboard's.
    val areWidgetsShown = model.widgetOverlayServerId != null
    androidx.compose.runtime.LaunchedEffect(areWidgetsShown) { if (areWidgetsShown) pressed.releaseAll() }
    val state = model.screenKeys
    val isShifted = state?.shift?.let { it == ModifierCap.ONCE || it == ModifierCap.LOCKED } == true ||
        pressed.down.keys.any { byUsage[it]?.role == ScreenKeyRole.SHIFT }
    val spaceName = stringResource(R.string.key_space)
    BoxWithConstraints(
        modifier = modifier.pointerInput(pressed) {
            awaitPointerEventScope {
                while (true) {
                    val event = awaitPointerEvent()
                    // The system took the touches: releases Compose makes up, with no MotionEvent, are not taps.
                    val isCancelled = event.motionEvent == null
                    for (change in event.changes) {
                        val finger = change.id.value
                        if (change.changedToDown()) {
                            // The size of now: the grip between the halves changes it without starting this block again.
                            val unitWidth = size.width / screenKeyboardUnitsWide()
                            val unitHeight = size.height / screenKeyboardRowCount().toDouble()
                            val usage = layout.keyAt(change.position.x / unitWidth, change.position.y / unitHeight) ?: continue
                            val key = byUsage[usage] ?: continue
                            if (pressed.press(finger, key)) haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                        } else if (!change.pressed) {
                            pressed.release(finger, isCancelled)
                        }
                        change.consume()
                    }
                }
            }
        },
    ) {
        val unitWidth = maxWidth / screenKeyboardUnitsWide().toFloat()
        val unitHeight = maxHeight / screenKeyboardRowCount().toFloat()
        keys.forEach { key ->
            val cap = when (key.role) {
                ScreenKeyRole.CONTROL -> state?.control
                ScreenKeyRole.OPTION -> state?.option
                ScreenKeyRole.SHIFT -> state?.shift
                ScreenKeyRole.COMMAND -> state?.command
                ScreenKeyRole.FUNCTION -> if (pressed.isFunctionLatched) ModifierCap.ONCE else null
                ScreenKeyRole.CAPS_LOCK -> if (state?.isCapsLockOn == true) ModifierCap.LOCKED else null
                else -> null
            } ?: ModifierCap.OFF
            KeyCap(
                key, unitWidth, unitHeight,
                isPressed = pressed.down[key.usage] == true, state = cap, isShifted = isShifted, isFunctionOn = pressed.isFunctionOn,
                name = if (key.usage == SPACE_USAGE) spaceName else key.label,
            ) {
                // A screen reader's double tap.
                pressed.press(-1L, key)
                pressed.release(-1L, isCancelled = false)
            }
        }
    }
}

/** One key as it is drawn; the keyboard takes the touches. */
@Composable
private fun KeyCap(
    key: ScreenKey,
    unitWidth: Dp,
    unitHeight: Dp,
    isPressed: Boolean,
    state: ModifierCap,
    isShifted: Boolean,
    isFunctionOn: Boolean,
    name: String,
    onActivate: () -> Unit,
) {
    val left = key.rects.minOf { it.x }
    val top = key.rects.minOf { it.y }
    val right = key.rects.maxOf { it.x + it.width }
    val bottom = key.rects.maxOf { it.y + it.height }
    val activate by rememberUpdatedState(onActivate)
    val colors = MaterialTheme.colorScheme
    val brand = MaterialTheme.brand.brand
    val isWhiteKey = key.role == ScreenKeyRole.CHARACTER || key.usage == SPACE_USAGE
    val isDark = colors.background == Color.Black
    // A key stands out from what is behind it: white in the light appearance, a lighter grey in the dark one.
    val fill = when {
        isPressed -> if (isDark) Color(0xFF636366) else Color(0xFFAEAEB2)
        state == ModifierCap.LOCKED -> brand
        state == ModifierCap.ONCE -> brand.copy(alpha = 0.6f)
        isWhiteKey -> if (isDark) Color(0xFF48484A) else Color.White
        else -> if (isDark) Color(0xFF3A3A3C) else Color(0xFFD1D1D6)
    }
    val ink = if (!isPressed && (state == ModifierCap.ONCE || state == ModifierCap.LOCKED)) Color.White else colors.onSurface
    Box(
        modifier = Modifier
            .offset(unitWidth * left.toFloat(), unitHeight * top.toFloat())
            .size(unitWidth * (right - left).toFloat(), unitHeight * (bottom - top).toFloat())
            .semantics {
                contentDescription = name
                role = Role.Button
                onClick {
                    activate()
                    true
                }
            },
    ) {
        Canvas(Modifier.fillMaxSize()) {
            val rects = key.rects.map {
                Rect(
                    Offset(((it.x - left) * unitWidth.toPx()).toFloat(), ((it.y - top) * unitHeight.toPx()).toFloat()),
                    Size((it.width * unitWidth.toPx()).toFloat(), (it.height * unitHeight.toPx()).toFloat()),
                )
            }
            drawKey(key, rects, fill, ink, isLocked = state == ModifierCap.LOCKED, isShifted = isShifted, isFunctionOn = isFunctionOn)
        }
    }
}

private fun DrawScope.drawKey(key: ScreenKey, rects: List<Rect>, fill: Color, ink: Color, isLocked: Boolean, isShifted: Boolean, isFunctionOn: Boolean) {
    val main = rects.last()
    val gap = minOf(3.dp.toPx(), size.height * 0.06f)
    // Return of a JIS or ISO keyboard is two rectangles in one shape.
    var shape = Path()
    rects.forEach { rect ->
        val part = Path().apply { addRoundRect(RoundRect(rect.deflate(gap), CornerRadius(minOf(7.dp.toPx(), rect.height * 0.18f)))) }
        shape = if (shape.isEmpty) part else Path.combine(PathOperation.Union, shape, part)
    }
    drawPath(shape, fill)
    // Return's sign goes where both of its parts are.
    val area = if (rects.size > 1) Rect(Offset(main.left, rects.first().top), main.size) else main
    val height = minOf(area.height, 56.dp.toPx())
    val room = main.width - 10.dp.toPx()
    val functionLabel = key.functionLabel
    val shifted = key.shiftedLabel
    val faint = ink.copy(alpha = 0.55f)
    when {
        isFunctionOn && functionLabel != null -> drawLabel(functionLabel, height * 0.34f, ink, area.center, room)
        shifted != null -> {
            drawLabel(shifted, height * 0.3f, if (isShifted) ink else faint, area.center - Offset(0f, height * 0.2f), room)
            drawLabel(key.label, height * 0.34f, if (isShifted) faint else ink, area.center + Offset(0f, height * 0.17f), room)
        }
        else -> {
            val share = if (key.role == ScreenKeyRole.CHARACTER) 0.42f else if (key.label.length > 1) 0.3f else 0.4f
            drawLabel(key.label, (if (area.height < height * 0.7f) height * 1.4f else height) * share, ink, area.center, room)
        }
    }
    if (isLocked) {
        val width = 16.dp.toPx()
        drawRoundRect(ink, Offset(area.center.x - width / 2, area.bottom - gap - 5.dp.toPx()), Size(width, 2.dp.toPx()), CornerRadius(1.dp.toPx()))
    }
}

/** A label around its middle; a word on a narrow key gets smaller. */
private fun DrawScope.drawLabel(text: String, height: Float, color: Color, center: Offset, room: Float) {
    val paint = android.graphics.Paint().apply {
        isAntiAlias = true
        textAlign = android.graphics.Paint.Align.CENTER
        typeface = android.graphics.Typeface.create("sans-serif-medium", android.graphics.Typeface.NORMAL)
        textSize = maxOf(height, 8.dp.toPx())
        this.color = color.toArgb()
    }
    // These arrows are drawn as emoji unless told otherwise.
    val label = if (text == "↩" || text == "↖" || text == "↘") "$text\uFE0E" else text
    val width = paint.measureText(label)
    if (room > 0 && width > room) paint.textSize *= room / width
    drawContext.canvas.nativeCanvas.drawText(label, center.x, center.y - (paint.ascent() + paint.descent()) / 2, paint)
}
