package com.dmng.deskmelt.android

import android.app.PictureInPictureParams
import android.graphics.Rect
import android.util.Rational
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import uniffi.dm_android.StageRect
import kotlin.math.roundToInt

/**
 * The window on the stage in Android's Picture in Picture window (A-79, the iPad's `StagePictureInPicture`): only its picture,
 * to watch. The activity itself becomes that window, so the stage draws nothing but the video there and the remote window
 * keeps its size.
 *
 * [place] is where the picture is on the screen (the system starts its animation there), null while the stage does not know it.
 */
data class WatchedPicture(val width: Double, val height: Double, val place: Rect?)

/**
 * Nobody watches (or hears) any window: the app is stopped, or only its Picture in Picture window is left and that window's
 * remote window is gone.
 */
internal fun isNothingWatched(isAppStopped: Boolean, isInPictureInPicture: Boolean, hasStageWindow: Boolean): Boolean =
    isAppStopped || (isInPictureInPicture && !hasStageWindow)

/**
 * Whether the stage is only watched: its window stays, and nothing of it changes the server. From Picture in Picture until the
 * app itself is on screen again: the system's window closed with its × leaves the app stopped, and nobody is back yet.
 */
internal class StageHold {
    var isHeld = false
        private set

    /** Picture in Picture began or ended, or the app stopped or came back. True when the stage is the user's again. */
    fun update(isAppStopped: Boolean, isInPictureInPicture: Boolean): Boolean {
        val wasHeld = isHeld
        isHeld = isInPictureInPicture || (wasHeld && isAppStopped)
        return wasHeld && !isHeld
    }
}

/** Android refuses a shape beyond these with an exception. */
private const val WIDEST_SHAPE = 2.39

/** The shape of the system's window for a picture of this size, as hundredths of the shorter side. */
internal fun pictureInPictureShape(width: Double, height: Double): kotlin.Pair<Int, Int> {
    if (!(width > 0 && height > 0)) return 16 to 9
    val shape = (width / height).coerceIn(1 / WIDEST_SHAPE, WIDEST_SHAPE)
    // The longer side is rounded down, so that the limit itself is never passed.
    return if (shape >= 1) (shape * 100 + 1e-6).toInt() to 100 else 100 to (100 / shape + 1e-6).toInt()
}

/** The picture in the middle of [areaWidth] x [areaHeight], as large as it fits, in its own shape. */
internal fun wholePictureRect(width: Double, height: Double, areaWidth: Int, areaHeight: Int): StageRect {
    if (!(width > 0 && height > 0) || areaWidth <= 0 || areaHeight <= 0) return StageRect(0, 0, areaWidth.coerceAtLeast(1), areaHeight.coerceAtLeast(1))
    val scale = minOf(areaWidth / width, areaHeight / height)
    val fittedWidth = (width * scale).roundToInt().coerceIn(1, areaWidth)
    val fittedHeight = (height * scale).roundToInt().coerceIn(1, areaHeight)
    return StageRect((areaWidth - fittedWidth) / 2, (areaHeight - fittedHeight) / 2, fittedWidth, fittedHeight)
}

internal fun pictureInPictureParams(picture: WatchedPicture, startsOnLeave: Boolean): PictureInPictureParams {
    val (width, height) = pictureInPictureShape(picture.width, picture.height)
    return PictureInPictureParams.Builder()
        .setAspectRatio(Rational(width, height))
        .setSourceRectHint(picture.place)
        .setAutoEnterEnabled(startsOnLeave)
        .build()
}

/** What the system's window shows once the window it was about is gone. */
@Composable
internal fun PictureInPictureClosed() {
    Box(Modifier.fillMaxSize().background(Color.Black), contentAlignment = Alignment.Center) {
        Text(
            stringResource(R.string.picture_in_picture_closed),
            color = Color.White,
            style = MaterialTheme.typography.bodySmall,
            textAlign = TextAlign.Center,
            modifier = Modifier.padding(8.dp),
        )
    }
}
