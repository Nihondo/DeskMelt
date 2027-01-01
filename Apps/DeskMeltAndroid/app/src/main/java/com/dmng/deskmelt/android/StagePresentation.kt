package com.dmng.deskmelt.android

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import uniffi.dm_android.StageRect
import uniffi.dm_android.WindowSummary
import kotlin.math.roundToInt

/** The video and these controls use the same point-to-pixel transform, including zoom and pan. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun BoxScope.RemoteWindowButtons(
    model: ClientViewModel, window: WindowSummary, left: Int, top: Int, width: Int, height: Int, showsCloseArea: Boolean = true,
    // Over a status that blocks the window (reconnecting, locked): only the close button acts, the others are just drawn.
    closeOnly: Boolean = false,
) {
    window.closeBounds?.takeIf { it.size == 4 }?.let { bounds ->
        // Not in trackpad mode (a touch moves the cursor wherever it is) nor while a dialog is open over the window (its
        // taps go to the dialog): the cursor's or the mouse's press is taken in `ClientViewModel.sendInput` instead.
        if (showsCloseArea) RemoteCloseButtonArea(model, window, bounds, left, top, width, height)
        return
    }
    val x = window.buttonX ?: return
    val y = window.buttonY ?: return
    if (window.isDisplay || window.frameWidth <= 0 || window.frameHeight <= 0 || width <= 0 || height <= 0) return
    val density = LocalDensity.current.density
    val scale = width / window.frameWidth
    // A Mac server's child window on a stage of its own (a settings window, P-child-stage) can only be closed, as on the
    // iPad (`StageView.windowButtons` with `isDialog`): its close button alone, at least 44 dp to touch (the iPad's target
    // is at least 30 pt high), since a finger that misses it clicks where macOS covers the window's own button (A-65).
    val isChild = window.parentWindowId != null
    val side = if (isChild) maxOf((22 * scale).toFloat(), 44 * density) else (22 * scale).toFloat()
    val centerY = (top + (y + 8) * height / window.frameHeight).toFloat()
    val closesRemote = model.settings?.closesRemoteWindow == true
    val labels = listOf(
        stringResource(if (closesRemote) R.string.menu_close_remote else R.string.menu_stop_viewing),
        stringResource(R.string.minimize_remote),
        stringResource(R.string.window_size_fit),
    )
    window.buttonBackground?.takeIf { it.size == 3 }?.let { rgb ->
        Box(Modifier.offset { IntOffset((left + (x - 4) * scale).roundToInt(), (centerY - 13 * scale).roundToInt()) }
            .size((70 * scale / density).toFloat().dp, (26 * scale / density).toFloat().dp)
            .background(Color(rgb[0].toFloat().coerceIn(0f, 1f), rgb[1].toFloat().coerceIn(0f, 1f), rgb[2].toFloat().coerceIn(0f, 1f)), RoundedCornerShape(50)))
    }
    // The indicator is as wide for a window that can only be closed: the background spans three buttons.
    listOf(Color(0xFFFF6058), Color(0xFFFFBD2E), Color(0xFF28C840)).take(if (isChild) 1 else 3).forEachIndexed { index, color ->
        val centerX = (left + (x + 8 + index * 23) * scale).toFloat()
        val isActive = index == 0 || !closeOnly
        Box(
            modifier = Modifier.offset { IntOffset((centerX - side / 2).roundToInt(), (centerY - side / 2).roundToInt()) }
                .size((side / density).dp)
                .then(
                    if (!isActive) Modifier else Modifier
                        .semantics { contentDescription = labels[index] }
                        .combinedClickable(
                            onClick = {
                                when (index) {
                                    0 -> model.closeFromButton(window.stageId, forced = false)
                                    1 -> model.minimizeRemote(window.stageId)
                                    else -> model.setStageWindowKeepsSize(!model.stageWindowKeepsSize())
                                }
                            },
                            onLongClick = if (index == 0) ({ model.closeFromButton(window.stageId, forced = true) }) else null,
                        ),
                ),
            contentAlignment = Alignment.Center,
        ) {
            Box(Modifier.size((16 * scale / density).toFloat().dp).background(color, CircleShape).border(0.5.dp, Color.Black.copy(alpha = 0.15f), CircleShape))
        }
    }
}

/**
 * A Windows window's own close button is in the video: a clear area over it takes the touch and follows the Close Button
 * setting, as on the iPad and the Mac and Windows clients (touch and hold closes it on the remote machine).
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun BoxScope.RemoteCloseButtonArea(
    model: ClientViewModel, window: WindowSummary, bounds: List<Double>, left: Int, top: Int, width: Int, height: Int,
) {
    if (window.frameWidth <= 0 || window.frameHeight <= 0 || width <= 0 || height <= 0) return
    val density = LocalDensity.current.density
    val scaleX = width / window.frameWidth
    val scaleY = height / window.frameHeight
    val closesRemote = model.settings?.closesRemoteWindow == true
    val label = stringResource(if (closesRemote) R.string.menu_close_remote else R.string.menu_stop_viewing)
    Box(
        modifier = Modifier.offset { IntOffset((left + bounds[0] * scaleX).roundToInt(), (top + bounds[1] * scaleY).roundToInt()) }
            .size((bounds[2] * scaleX / density).toFloat().dp, (bounds[3] * scaleY / density).toFloat().dp)
            .semantics { contentDescription = label }
            .combinedClickable(
                onClick = { model.closeFromButton(window.stageId, forced = false) },
                onLongClick = { model.closeFromButton(window.stageId, forced = true) },
            ),
    )
}

/** Blocks remote gestures while a stream is reconnecting, locked, or in another user's session, tells that the server
 *  cannot send a window input (W-45) until OK is pressed, and offers the entire screen while a system dialog that no window
 *  shows is open on the remote Mac (M-21) or while it is locked, beside Unlock… (M-20). On a PC that lets clients control
 *  administrator windows and prompts (W-136) it asks for the user's consent with Allow. */
@Composable
fun BoxScope.StageStatus(model: ClientViewModel, windowId: UInt) {
    val status = model.snapshot?.windowStatuses?.firstOrNull { it.windowId == windowId } ?: return
    var unlocking by remember(windowId) { mutableStateOf(false) }
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.55f))
        .pointerInput(status) { detectTapGestures { } }, contentAlignment = Alignment.Center) {
        // The content may be 360 dp wide, as on the iPad (its text is up to 360 pt, the card's padding outside that): narrower,
        // Unlock… and Open Entire Screen (M-20) no longer fit side by side. 456 = 360 + 2 × 24 (outer) + 2 × 24 (inner).
        Column(Modifier.widthIn(max = 456.dp).padding(24.dp).background(MaterialTheme.colorScheme.surface, BrandShapes.Card).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Text(status.message, color = MaterialTheme.colorScheme.onSurface)
            if (status.canUnlock && status.canOpenDisplay) {
                // Beside Unlock… (M-20) Open Entire Screen is the quieter of the two. As on the iPad (`ViewThatFits`), the two
                // stand side by side, the main button first, and one above the other only where the card is too narrow.
                FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally),
                    verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    BrandButton(onClick = { unlocking = true }) { Text(stringResource(R.string.unlock_action)) }
                    OutlinedButton(onClick = { model.statusAction(windowId) }) { Text(stringResource(R.string.open_entire_screen)) }
                }
            } else {
                if (status.canUnlock) BrandButton(onClick = { unlocking = true }) { Text(stringResource(R.string.unlock_action)) }
                // Alone (a system dialog, M-21) it is the button.
                if (status.canOpenDisplay) BrandButton(onClick = { model.statusAction(windowId) }) {
                    Text(stringResource(R.string.open_entire_screen))
                }
            }
            if (status.canAllow) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally),
                    verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    BrandButton(onClick = { model.setElevatedInput(true) }) { Text(stringResource(R.string.allow)) }
                    if (status.canDismiss) OutlinedButton(onClick = { model.statusAction(windowId) }) { Text(stringResource(R.string.not_now)) }
                }
            } else if (status.canDismiss) BrandButton(onClick = { model.statusAction(windowId) }) { Text(stringResource(R.string.ok)) }
        }
    }
    if (unlocking) {
        StageSheetMark(model)
        UnlockDialog(model.snapshot?.serverName.orEmpty(), onUnlock = { model.unlock(it) }, onDismiss = { unlocking = false })
    }
}
