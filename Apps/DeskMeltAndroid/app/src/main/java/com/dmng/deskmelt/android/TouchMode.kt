package com.dmng.deskmelt.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import uniffi.dm_android.MapInfo
import uniffi.dm_android.StageRect
import uniffi.dm_android.StageViewport
import uniffi.dm_android.ViewFrame
import uniffi.dm_android.VirtualCursor

/** How a finger points at the stage (`dm_client_core::touch::TouchMode`; iOS's `TouchMode`): where it is, or with a cursor. */
enum class TouchMode(val debugName: String) {
    /**
     * The finger points where it touches: a tap clicks there, one finger scrolls, a long press then a move drags (lifting
     * without moving right-clicks), two fingers move the zoomed-in view.
     */
    Touch("touch"),

    /** The stage is a trackpad that moves a cursor; two fingers scroll. */
    Trackpad("trackpad"),
    ;

    fun toggled(): TouchMode = if (this == Touch) Trackpad else Touch

    companion object {
        /** The launch extra `--es touch`; the names of earlier versions (the removed "direct" mode too) mean touch. */
        fun fromDebugName(name: String?): TouchMode? = when (name) {
            "touch", "oneFingerScroll", "direct" -> Touch
            "trackpad" -> Trackpad
            else -> null
        }
    }
}

/**
 * Where the window's picture is on the stage and how far the remote window's points are from the stage's pixels: what the
 * gestures need to turn finger movement into the remote's units. [remotePointsPerPixel] is the window's width in points
 * over the picture's width in pixels (1 / density where the window has the stage's size).
 */
data class StageLayout(val content: StageRect, val remotePointsPerPixel: Double, val density: Float) {
    /** The picture's size in dp, which the trackpad cursor's movement is counted in. */
    val contentWidthDp: Double get() = content.width / density.toDouble()
    val contentHeightDp: Double get() = content.height / density.toDouble()
}

/** Whether the point is on the window's picture (its edges count): the rest of the stage is black bars. */
fun isInsidePicture(x: Float, y: Float, left: Int, top: Int, width: Int, height: Int): Boolean =
    x >= left && x <= left + width && y >= top && y <= top + height

/** The trackpad mode's cursor: the Rust model with its position as Compose state, so that the stage can draw it. */
class StageCursor {
    private val cursor = VirtualCursor()
    var x by mutableDoubleStateOf(cursor.x())
        private set
    var y by mutableDoubleStateOf(cursor.y())
        private set

    /** Moves by a share of the picture without the speed-up (the view scrolled under the cursor). */
    fun translate(dx: Double, dy: Double) {
        cursor.translate(dx, dy)
        x = cursor.x()
        y = cursor.y()
    }

    /** A finger moved by `dx`, `dy` dp over a picture of `widthDp` × `heightDp`. */
    fun moveBy(dx: Double, dy: Double, widthDp: Double, heightDp: Double) {
        cursor.moveBy(dx, dy, widthDp, heightDp)
        x = cursor.x()
        y = cursor.y()
    }

    /** The server's pointer is somewhere else, moved by another client: it goes on from there (G-118). */
    fun take(x: Double, y: Double) {
        cursor.takePosition(x, y)
        this.x = cursor.x()
        this.y = cursor.y()
    }

    private var areas: List<Double> = emptyList()

    /**
     * The dialogs over the window the cursor may also go over (A-68), four numbers each (x, y, width, height in shares of
     * the picture, possibly outside 0…1); a cursor over one that went comes back to the nearest place it may be.
     */
    fun setAreas(areas: List<Double>) {
        if (areas == this.areas) return
        this.areas = areas
        cursor.setAreas(areas)
        x = cursor.x()
        y = cursor.y()
    }
}

/**
 * What the stage shows of the window's video: the Rust [StageViewport] (fit or keep, zoom, pan, keyboard shift) with its
 * results as Compose state. Call [refresh] after anything that moved the video; [isMovedByUser] counts those that should
 * show the map.
 */
class StageView {
    val viewport = StageViewport()
    var frame by mutableStateOf(ViewFrame(0.0, 0.0, 0.0, 0.0))
        private set
    var map by mutableStateOf<MapInfo?>(null)
        private set

    /** Counts what moved the video by a finger or the keyboard: the map shows again with each. */
    var movedByUser by mutableIntStateOf(0)
        private set

    /** A finger touched the stage: the map shows again (a touch where the faded map was still reaches the window). */
    fun touched() {
        if (map != null) movedByUser++
    }

    fun refresh(isMovedByUser: Boolean = false) {
        frame = viewport.frame()
        map = viewport.map()
        if (isMovedByUser) movedByUser++
    }
}
