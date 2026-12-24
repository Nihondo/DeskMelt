package com.dmng.deskmelt.android

import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.isAltPressed
import androidx.compose.ui.input.pointer.isCapsLockOn
import androidx.compose.ui.input.pointer.isCtrlPressed
import androidx.compose.ui.input.pointer.isMetaPressed
import androidx.compose.ui.input.pointer.isPrimaryPressed
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.isShiftPressed
import androidx.compose.ui.input.pointer.pointerInput
import uniffi.dm_android.ClickCounter
import uniffi.dm_android.StageButton
import uniffi.dm_android.StageInput

/** Whether a mouse is pointing at the stage and where (px in the stage), so that the server's cursor can be drawn there (A-37). */
class StageMouse {
    var position by mutableStateOf<Offset?>(null)
}


/**
 * An attached mouse as the remote window's mouse (A-37): hovering moves the pointer, the primary button clicks and drags, the
 * secondary button right-clicks and the wheel scrolls by lines. Positions are 0…1 of the window's picture, as the fingers'.
 * The mouse's events are consumed here, so that the finger gestures behind it (which would read a press as a touch) never see
 * them; touch events pass. [logsEvents]: log each event (debuggable builds).
 */
fun Modifier.stageMouse(mouse: StageMouse, logsEvents: Boolean = false, layout: () -> StageLayout, onInput: (StageInput) -> Unit): Modifier = pointerInput(mouse) {
    val clicks = ClickCounter()
    awaitPointerEventScope {
        var pressed: StageButton? = null
        var clickCount = 1L
        while (true) {
            val event = awaitPointerEvent()
            val change = event.changes.firstOrNull { it.type == PointerType.Mouse } ?: continue
            // Debuggable builds only ([logsEvents]; a move comes 60 to 120 times a second, the line is not built otherwise):
            // which mouse events reach the stage, for an automated check.
            if (logsEvents) android.util.Log.v("DeskMelt", "mouse: ${event.type} at ${change.position.x.toInt()},${change.position.y.toInt()} buttons=${event.buttons.isPrimaryPressed}/${event.buttons.isSecondaryPressed}")
            val content = layout().content
            if (content.width <= 0 || content.height <= 0) continue
            val x = ((change.position.x - content.left) / content.width).toDouble().coerceIn(0.0, 1.0)
            val y = ((change.position.y - content.top) / content.height).toDouble().coerceIn(0.0, 1.0)
            // A press or the wheel on the black bars beside the picture is not on the window (A-41, as a finger's touch is not,
            // A-26): it would otherwise land on the nearest edge of the window (a double click on the black bar next to the title
            // bar zoomed the window). Moving is clamped as before, and a drag that began on the picture ends wherever it is released.
            val isOnPicture = isInsidePicture(change.position.x, change.position.y, content.left, content.top, content.width, content.height)
            val meta = event.keyboardModifiers.let {
                (if (it.isShiftPressed) 0x1 else 0) or (if (it.isAltPressed) 0x2 else 0) or (if (it.isCtrlPressed) 0x1000 else 0) or
                    (if (it.isMetaPressed) 0x10000 else 0) or (if (it.isCapsLockOn) 0x100000 else 0)
            }
            when (event.type) {
                PointerEventType.Exit -> if (pressed == null) mouse.position = null
                PointerEventType.Enter, PointerEventType.Move -> {
                    mouse.position = change.position
                    val button = pressed
                    if (button != null) onInput(StageInput.MouseDrag(button, x, y, meta)) else onInput(StageInput.MouseMove(x, y, meta))
                }
                PointerEventType.Press -> if (change.changedToDown() && isOnPicture) {
                    mouse.position = change.position
                    val button = if (event.buttons.isSecondaryPressed) StageButton.RIGHT else StageButton.LEFT
                    pressed = button
                    clickCount = if (button == StageButton.LEFT) {
                        // The counter's distance is in dp, as for a finger (`StageGestures`); px would shrink it by the density.
                        clicks.click(x * content.width / density, y * content.height / density, SystemClock.uptimeMillis())
                    } else {
                        1L
                    }
                    onInput(StageInput.MouseMove(x, y, meta))
                    onInput(StageInput.MouseDown(button, x, y, clickCount, meta))
                }
                PointerEventType.Release -> if (change.changedToUp()) {
                    val button = pressed
                    if (button != null) onInput(StageInput.MouseUp(button, x, y, clickCount, meta))
                    pressed = null
                }
                PointerEventType.Scroll -> if (isOnPicture) {
                    // Rust turns the notches into the server's lines (`wheel::lines_for_notches`) and drops a turn of no line.
                    val notches = change.scrollDelta
                    onInput(StageInput.Wheel(x, y, notches.x, notches.y, meta))
                }
            }
            event.changes.filter { it.type == PointerType.Mouse }.forEach { it.consume() }
        }
    }
}
