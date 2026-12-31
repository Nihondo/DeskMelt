package com.dmng.deskmelt.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import uniffi.dm_android.VirtualPadElement
import uniffi.dm_android.VirtualPadKind
import uniffi.dm_android.VirtualPadPress
import uniffi.dm_android.VirtualPadTouches
import uniffi.dm_android.virtualPadElements
import uniffi.dm_android.virtualPadGap
import uniffi.dm_android.virtualPadHeight
import uniffi.dm_android.virtualPadStickScale
import uniffi.dm_android.virtualPadWidth

/** The device id the on-screen pad has among the controllers whose input is merged (a real one is never negative). */
const val VIRTUAL_PAD_DEVICE_ID = -1000

/** Nothing pressed on a group of the on-screen pad. */
val EMPTY_VIRTUAL_PAD_PRESS = VirtualPadPress(emptyList(), false, false, 0.0, 0.0, 0.0, 0.0)

private val MARGIN = 16.dp
/** The least room between the two groups. */
private const val MIDDLE_DP = 20f

/**
 * The side of the D-pad (the layout's unit, the iPad's `VirtualGamepadOverlay.unit(for:)`): about a thumb's reach, smaller on
 * a phone, and small enough that the two groups leave room between them and take at most half the height.
 */
private fun unitDp(areaWidthDp: Float, areaHeightDp: Float, hasOwnArea: Boolean): Float {
    val preferred = if (!hasOwnArea && minOf(areaWidthDp, areaHeightDp) < 600f) 120f else 160f
    val fitting = (areaWidthDp / 2f - 16f - MIDDLE_DP / 2f - virtualPadGap().toFloat()) / (1f + virtualPadStickScale().toFloat())
    // In an area of its own it takes the height there is; its height is linear in the unit.
    val base = virtualPadHeight(0.0).toFloat()
    val high = if (hasOwnArea) (areaHeightDp - 16f - base) / (virtualPadHeight(1.0).toFloat() - base) else areaHeightDp / 2f
    return maxOf(minOf(preferred, fitting, high), 60f)
}

/**
 * The on-screen game pad over the window, for the apps that show it (A-38, A-58; the iPad's `VirtualGamepadOverlay`): the
 * D-pad group with the left stick in the bottom-left corner and the face buttons with the right stick in the bottom-right one.
 * What it presses joins the controllers' input (merged with theirs, its sticks without a controller's dead zone) and is sent
 * as the keys of the app's profile, or as a pad where the app gets one: its triggers are either let go or fully pressed. It
 * covers only its two groups: touches elsewhere reach the window. [hasOwnArea]: in the lower half of the stage (A-75) it is as
 * large as that allows, halfway up, where the thumbs of two hands are.
 */
@Composable
fun BoxScope.VirtualGamepadOverlay(model: ClientViewModel, bottomInsetDp: Float, hasOwnArea: Boolean = false) {
    val density = LocalDensity.current
    var areaDp by remember { mutableStateOf(Size.Zero) }
    // Shown, it counts as a pad even while nothing is touched: the server can show its controller before the first press.
    DisposableEffect(Unit) {
        model.virtualPadShown()
        onDispose { model.virtualPadHidden() }
    }
    Box(
        modifier = Modifier.fillMaxSize().padding(bottom = bottomInsetDp.dp).onSizeChanged { areaDp = it.toDp(density.density) },
    ) {
        val unit = unitDp(areaDp.width, areaDp.height, hasOwnArea)
        val (left, right) = if (hasOwnArea) Alignment.CenterStart to Alignment.CenterEnd else Alignment.BottomStart to Alignment.BottomEnd
        val bottom = if (hasOwnArea) 0.dp else MARGIN
        if (areaDp.width > 0f && areaDp.height > 0f) {
            VirtualPadGroup(model, isLeft = true, unitDp = unit, modifier = Modifier.align(left).padding(start = MARGIN, bottom = bottom))
            VirtualPadGroup(model, isLeft = false, unitDp = unit, modifier = Modifier.align(right).padding(end = MARGIN, bottom = bottom))
        }
    }
}

private fun androidx.compose.ui.unit.IntSize.toDp(density: Float) = Size(width / density, height / density)

/**
 * One group: a finger that begins on the stick moves it until it lifts; any other finger presses what is under it and follows
 * it as it slides; several fingers press together (`VirtualPadTouches`, the shared `VirtualGamepadTouches`). L3 / R3 are the
 * small buttons above the sticks, or a double tap on a stick whose second touch stays down (G-86, A-59).
 */
@Composable
private fun VirtualPadGroup(model: ClientViewModel, isLeft: Boolean, unitDp: Float, modifier: Modifier) {
    val density = LocalDensity.current.density
    val elements = remember(isLeft, unitDp) { virtualPadElements(isLeft, unitDp.toDouble()) }
    val widthDp = remember(unitDp) { virtualPadWidth(unitDp.toDouble()).toFloat() }
    val heightDp = remember(unitDp) { virtualPadHeight(unitDp.toDouble()).toFloat() }
    val touches = remember(isLeft, unitDp) { VirtualPadTouches(isLeft, unitDp.toDouble()) }
    var pressed by remember { mutableStateOf(EMPTY_VIRTUAL_PAD_PRESS) }
    val description = stringResource(R.string.on_screen_game_pad)
    Canvas(
        modifier = modifier
            .size(widthDp.dp, heightDp.dp)
            .semantics { contentDescription = description }
            .pointerInput(isLeft, unitDp) {
                try {
                    awaitPointerEventScope {
                        while (true) {
                            val event = awaitPointerEvent()
                            // A cancelled gesture (the system took the touches) comes as releases Compose makes up,
                            // with no MotionEvent: they are not taps (`ended` without a time, as the iPad's
                            // touchesCancelled), or a second touch soon after would count as a double tap (review 2026-12-08).
                            val isCancelled = event.motionEvent == null
                            // Each finger by its pointer id, where it is now (px → the group's dp).
                            for (change in event.changes) {
                                val id = change.id.value.toULong()
                                val x = (change.position.x / density).toDouble()
                                val y = (change.position.y / density).toDouble()
                                val time = change.uptimeMillis / 1000.0
                                when {
                                    change.changedToDown() -> touches.began(id, x, y, time)
                                    change.changedToUp() || !change.pressed -> touches.ended(id, if (isCancelled) null else time)
                                    else -> touches.moved(id, x, y, time)
                                }
                            }
                            val now = touches.press()
                            if (now != pressed) {
                                pressed = now
                                model.virtualPadPressed(isLeft, now)
                            }
                            event.changes.forEach { it.consume() }
                        }
                    }
                } finally {
                    // The group went away or was laid out again: nothing of it stays pressed.
                    touches.reset()
                    if (pressed != EMPTY_VIRTUAL_PAD_PRESS) {
                        pressed = EMPTY_VIRTUAL_PAD_PRESS
                        model.virtualPadPressed(isLeft, EMPTY_VIRTUAL_PAD_PRESS)
                    }
                }
            },
    ) {
        elements.forEach { element -> drawElement(element, pressed, density) }
    }
}

private fun androidx.compose.ui.graphics.drawscope.DrawScope.drawElement(element: VirtualPadElement, pressed: VirtualPadPress, density: Float) {
    val isOn = when (element.kind) {
        VirtualPadKind.BUTTON -> element.keyCode in pressed.keyCodes
        VirtualPadKind.LEFT_TRIGGER -> pressed.leftTrigger
        VirtualPadKind.RIGHT_TRIGGER -> pressed.rightTrigger
        VirtualPadKind.DPAD -> false
        VirtualPadKind.LEFT_STICK, VirtualPadKind.RIGHT_STICK -> false
    }
    if (element.kind == VirtualPadKind.LEFT_STICK || element.kind == VirtualPadKind.RIGHT_STICK) {
        val isLeft = element.kind == VirtualPadKind.LEFT_STICK
        val (x, y) = if (isLeft) pressed.leftStickX to pressed.leftStickY else pressed.rightStickX to pressed.rightStickY
        // Pressed in: L3 / R3 (`KEYCODE_BUTTON_THUMBL` / `THUMBR`) from its button or a double tap.
        val isPressedIn = (if (isLeft) 106 else 107) in pressed.keyCodes
        drawStick(element, x.toFloat(), y.toFloat(), isPressedIn, density)
        return
    }
    val topLeft = Offset((element.x * density).toFloat(), (element.y * density).toFloat())
    val size = Size((element.width * density).toFloat(), (element.height * density).toFloat())
    val fill = Color.White.copy(alpha = if (isOn) 0.55f else 0.16f)
    val line = Color.White.copy(alpha = 0.55f)
    if (element.isRound) {
        drawCircle(fill, radius = size.width / 2f, center = topLeft + Offset(size.width / 2f, size.height / 2f))
        drawCircle(line, radius = size.width / 2f, center = topLeft + Offset(size.width / 2f, size.height / 2f), style = Stroke(1.5f * density))
    } else {
        val corner = CornerRadius(10f * density, 10f * density)
        drawRoundRect(fill, topLeft, size, corner)
        drawRoundRect(line, topLeft, size, corner, style = Stroke(1.5f * density))
    }
    if (element.kind == VirtualPadKind.DPAD) {
        // The four arms, lit where the finger presses (the keys held tell which).
        val centre = topLeft + Offset(size.width / 2f, size.height / 2f)
        val arm = size.width * 0.3f
        listOf(19 to Offset(0f, -arm), 20 to Offset(0f, arm), 21 to Offset(-arm, 0f), 22 to Offset(arm, 0f)).forEach { (code, delta) ->
            val on = code in pressed.keyCodes
            drawCircle(Color.White.copy(alpha = if (on) 0.7f else 0.3f), radius = size.width * 0.09f, center = centre + delta)
        }
    } else {
        drawContext.canvas.nativeCanvas.apply {
            val paint = android.graphics.Paint().apply {
                color = android.graphics.Color.WHITE
                textAlign = android.graphics.Paint.Align.CENTER
                textSize = (if (element.isRound) size.width * 0.38f else size.height * 0.4f)
                isAntiAlias = true
                isFakeBoldText = true
            }
            drawText(element.label, topLeft.x + size.width / 2f, topLeft.y + size.height / 2f + paint.textSize / 3f, paint)
        }
    }
}

/**
 * A stick's base and its knob, moved as far as the stick is pushed (up is up on the screen); the base is lit and its edge bright
 * while the stick is pressed in (the iPad's `drawStick`).
 */
private fun androidx.compose.ui.graphics.drawscope.DrawScope.drawStick(element: VirtualPadElement, x: Float, y: Float, isPressedIn: Boolean, density: Float) {
    val size = (element.width * density).toFloat()
    val centre = Offset(((element.x + element.width / 2) * density).toFloat(), ((element.y + element.height / 2) * density).toFloat())
    val isPushed = x != 0f || y != 0f
    drawCircle(Color.White.copy(alpha = if (isPressedIn) 0.4f else 0.16f), radius = size / 2f, center = centre)
    drawCircle(Color.White.copy(alpha = if (isPushed || isPressedIn) 0.9f else 0.55f), radius = size / 2f, center = centre, style = Stroke(1.5f * density))
    val knob = size * 0.45f
    val reach = (size - knob) / 2f
    drawCircle(Color.White.copy(alpha = if (isPushed) 0.7f else 0.4f), radius = knob / 2f, center = centre + Offset(x * reach, -y * reach))
}
