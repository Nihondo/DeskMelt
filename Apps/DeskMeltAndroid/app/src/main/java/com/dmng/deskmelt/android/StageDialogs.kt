package com.dmng.deskmelt.android

import uniffi.dm_android.StageInput
import uniffi.dm_android.StageRect

/** A dialog and where it is on the stage, in pixels (A-35). */
data class DialogPlacement(val windowId: UInt, val rect: StageRect)

/**
 * Sends the pointer input of the stage to the window it is over. The gestures give positions as fractions of the parent's
 * picture; a dialog over it takes what is inside its own rectangle, as fractions of itself. A press decides where the
 * touch goes until it ends, so that a drag that leaves the dialog goes on in it.
 */
class DialogRouter {
    private var pressedWindow: UInt? = null

    /** The window to send [input] to (null: the parent) and the input as that window gets it. */
    fun route(input: StageInput, content: StageRect, dialogs: List<DialogPlacement>): Pair<UInt?, StageInput> {
        if (dialogs.isEmpty() && pressedWindow == null) return null to input
        return when (input) {
            is StageInput.MouseDown -> {
                val target = hit(input.x, input.y, content, dialogs)
                pressedWindow = target?.windowId
                send(input, input.x, input.y, content, target, dialogs) { x, y -> input.copy(x = x, y = y) }
            }
            is StageInput.MouseDrag -> send(input, input.x, input.y, content, pressed(dialogs), dialogs) { x, y -> input.copy(x = x, y = y) }
            is StageInput.MouseUp -> {
                val target = pressed(dialogs)
                pressedWindow = null
                send(input, input.x, input.y, content, target, dialogs) { x, y -> input.copy(x = x, y = y) }
            }
            is StageInput.MouseMove -> send(input, input.x, input.y, content, hit(input.x, input.y, content, dialogs), dialogs) { x, y -> input.copy(x = x, y = y) }
            is StageInput.Wheel -> send(input, input.x, input.y, content, hit(input.x, input.y, content, dialogs), dialogs) { x, y -> input.copy(x = x, y = y) }
            is StageInput.Scroll -> send(input, input.x, input.y, content, hit(input.x, input.y, content, dialogs), dialogs) { x, y -> input.copy(x = x, y = y) }
            else -> null to input
        }
    }

    private fun pressed(dialogs: List<DialogPlacement>): DialogPlacement? = pressedWindow?.let { id -> dialogs.firstOrNull { it.windowId == id } }

    /** The frontmost dialog the position (a fraction of the parent's picture) is over. */
    private fun hit(x: Double, y: Double, content: StageRect, dialogs: List<DialogPlacement>): DialogPlacement? {
        val px = content.left + x * content.width
        val py = content.top + y * content.height
        return dialogs.lastOrNull { px >= it.rect.left && px < it.rect.left + it.rect.width && py >= it.rect.top && py < it.rect.top + it.rect.height }
    }

    private inline fun send(
        input: StageInput, x: Double, y: Double, content: StageRect, target: DialogPlacement?, dialogs: List<DialogPlacement>,
        moved: (Double, Double) -> StageInput,
    ): Pair<UInt?, StageInput> {
        if (target == null) return null to input
        val px = content.left + x * content.width
        val py = content.top + y * content.height
        val inside = moved(((px - target.rect.left) / target.rect.width).coerceIn(0.0, 1.0), ((py - target.rect.top) / target.rect.height).coerceIn(0.0, 1.0))
        return target.windowId to inside
    }
}
