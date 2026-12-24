package com.dmng.deskmelt.android

import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import kotlin.math.abs

/**
 * S-A6 (docs/plan/android-client-plan.md): reports what a game controller sends, to learn how the Retroid's built-in
 * controller (and others) appears to an app before the stage maps it to `GamepadPacket`. Nothing is sent to a server:
 * [onEvent] gets one line per button event and per noticeable change of an axis (also logcat, tag `DeskMeltPad`).
 */
class GamepadProbe(private val onEvent: (String) -> Unit) {
    private val lastLogged = HashMap<Pair<Int, Int>, Float>()

    /** The controllers the system knows (name, ids, sources, and the axes with their ranges). */
    fun devices(): List<String> = InputDevice.getDeviceIds().toList().mapNotNull { InputDevice.getDevice(it) }
        .filter { isController(it.sources) }
        .map { device ->
            val axes = device.motionRanges.joinToString(" ") { range ->
                "${MotionEvent.axisToString(range.axis).removePrefix("AXIS_")}[${"%.1f".format(range.min)}..${"%.1f".format(range.max)} flat=${"%.2f".format(range.flat)}]"
            }
            "#${device.id} '${device.name}' vendor=0x${device.vendorId.toString(16)} product=0x${device.productId.toString(16)} " +
                "controller=${device.controllerNumber} sources=0x${device.sources.toString(16)} axes: $axes"
        }

    /** True for an event from a controller (the activity then also hands it on as usual). */
    fun key(event: KeyEvent): Boolean {
        if (!isController(event.source) && !KeyEvent.isGamepadButton(event.keyCode)) return false
        val action = if (event.action == KeyEvent.ACTION_DOWN) "down" else "up"
        onEvent(
            "key ${KeyEvent.keyCodeToString(event.keyCode).removePrefix("KEYCODE_")} $action repeat=${event.repeatCount} " +
                "device=${event.deviceId} source=0x${event.source.toString(16)}",
        )
        return true
    }

    fun motion(event: MotionEvent): Boolean {
        if (event.source and InputDevice.SOURCE_JOYSTICK != InputDevice.SOURCE_JOYSTICK || event.action != MotionEvent.ACTION_MOVE) return false
        val device = event.device ?: return false
        for (range in device.motionRanges) {
            if (range.source and InputDevice.SOURCE_JOYSTICK == 0) continue
            val value = event.getAxisValue(range.axis)
            val key = event.deviceId to range.axis
            val previous = lastLogged[key] ?: 0f
            // Noticeable: a change of a tenth of the range, or arriving at / leaving the rest position.
            val step = (range.max - range.min) * 0.1f
            val isRest = abs(value) <= range.flat
            val wasRest = abs(previous) <= range.flat
            if (abs(value - previous) >= step || isRest != wasRest) {
                lastLogged[key] = value
                onEvent("axis ${MotionEvent.axisToString(range.axis).removePrefix("AXIS_")} ${"%.2f".format(value)} device=${event.deviceId}")
            }
        }
        return true
    }

    private fun isController(sources: Int): Boolean =
        sources and InputDevice.SOURCE_GAMEPAD == InputDevice.SOURCE_GAMEPAD ||
            sources and InputDevice.SOURCE_JOYSTICK == InputDevice.SOURCE_JOYSTICK
}
