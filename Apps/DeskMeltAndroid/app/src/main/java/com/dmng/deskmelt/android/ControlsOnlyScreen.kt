package com.dmng.deskmelt.android

import android.view.inputmethod.InputMethodManager
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.AutoAwesome
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.Monitor
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import uniffi.dm_android.ConnectionState
import uniffi.dm_android.Pair
import uniffi.dm_android.StageInput
import uniffi.dm_android.StageInputButton
import uniffi.dm_android.StageInputState
import uniffi.dm_android.StageHalves
import uniffi.dm_android.StageRect
import uniffi.dm_android.WindowSummary
import uniffi.dm_android.controlsOnlyPointsPerFingerPoint
import kotlin.math.roundToInt
import kotlin.math.roundToLong
import uniffi.dm_android.stageInputButtons
import uniffi.dm_android.stageInputPanel
import uniffi.dm_android.stageInputPressing

/** Narrower than this (dp) there is no drawn keyboard: the trackpad is large (the iPad's `FoldLayout.minimumWidth`). */
private const val CONTROLS_WIDE_DP = 600

/** The picture is not shown: there is nothing to scroll at its edges. */
private object NoEdges : StageEdges {
    override fun velocity(x: Double, y: Double) = Pair(0.0, 0.0)
    override fun held(x: Double, y: Double) = Pair(x, y)
    override fun scroll(dx: Double, dy: Double) = Pair(0.0, 0.0)
}

/**
 * "Headless Mode" (A-76, the iPad's `StageView.controlsOnly`): what is in the lower half of the stage takes the whole screen, and
 * the picture of the window that gets the input is not shown. On a narrow screen there is no drawn keyboard: the trackpad is
 * large, and text comes from this device's own keyboard. The window is never asked to change its size from here.
 */
@Composable
fun ControlsOnlyScreen(model: ClientViewModel) {
    val serverId = model.controlsServerId ?: return
    val windowId = model.stageWindowId
    val context = LocalContext.current
    val density = LocalDensity.current
    val snapshot = model.snapshot
    val windowSize = snapshot?.windowSizes?.firstOrNull { it.windowId == windowId }
    val isWindowUp = windowSize != null
    LaunchedEffect(serverId, windowId, isWindowUp) { if (isWindowUp) model.focusControlled() }

    // The trackpad: a picture as large as the window's points make it, although none is drawn.
    val pointsPerDp = controlsOnlyPointsPerFingerPoint()
    val pixelsPerPoint = density.density / pointsPerDp
    val content = StageRect(
        0, 0,
        ((windowSize?.width ?: 1.0) * pixelsPerPoint).roundToInt().coerceAtLeast(1),
        ((windowSize?.height ?: 1.0) * pixelsPerPoint).roundToInt().coerceAtLeast(1),
    )
    val layout = StageLayout(content, remotePointsPerPixel = 1.0 / pixelsPerPoint, density = density.density)
    val currentLayout by rememberUpdatedState(layout)
    // The dialogs where they are on the server: no stage keeps them in sight here.
    val dialogs = if (!isWindowUp) emptyList() else model.stageDialogs().filter { it.width > 0 && it.height > 0 }.map {
        DialogPlacement(
            it.windowId,
            StageRect(
                (it.offsetX * pixelsPerPoint).roundToInt(), (it.offsetY * pixelsPerPoint).roundToInt(),
                (it.width * pixelsPerPoint).roundToInt().coerceAtLeast(1), (it.height * pixelsPerPoint).roundToInt().coerceAtLeast(1),
            ),
        )
    }
    val currentDialogs by rememberUpdatedState(dialogs)
    val router = remember(serverId, windowId) { DialogRouter() }
    val cursor = remember(serverId, windowId) { StageCursor() }
    val neighbours = snapshot?.controls?.areas.orEmpty()
    SideEffect {
        // Over the dialogs as on the stage (`StageScreen`), and on to the screens beside the one that is worked on.
        cursor.setAreas(
            dialogs.filter { it.rect.width > 2 && it.rect.height > 2 }.flatMap {
                listOf(
                    (it.rect.left + 0.5) / content.width, (it.rect.top + 0.5) / content.height,
                    (it.rect.width - 1.5) / content.width, (it.rect.height - 1.5) / content.height,
                )
            } + neighbours,
        )
    }
    val pointer = remember(cursor) { DeckPointer(cursor) }
    val send = { input: StageInput ->
        if (windowId != null && isWindowUp) {
            val (target, routed) = router.route(input, currentLayout.content, currentDialogs)
            model.sendInput(target ?: windowId, serverId, routed)
        }
    }
    SideEffect {
        pointer.metaState = { model.screenPointerMetaState() }
        pointer.layout = { currentLayout.takeIf { isWindowUp } }
        pointer.send = send
    }
    // The cursor goes on from where the server's pointer is, unless a finger moves it now.
    val fingers = remember { TrackpadFingers() }
    CursorFollower(model, cursor, pointer, fingers, windowId)
    val haptics = LocalHapticFeedback.current
    val feedback = remember(serverId, windowId) { StageFeedback() }
    val longPressMillis = model.settings?.let { (it.longPressDuration * 1000).roundToLong() } ?: DEFAULT_LONG_PRESS_MILLIS
    val currentLongPressMillis by rememberUpdatedState(longPressMillis)
    val currentSend by rememberUpdatedState(send)
    val trackpad = Modifier
        .pointerInput(fingers) {
            awaitEachGesture {
                awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                fingers.areDown = true
                try {
                    do { val event = awaitPointerEvent(PointerEventPass.Final) } while (event.changes.any { it.pressed })
                } finally {
                    fingers.areDown = false
                }
            }
        }
        .stageGestures(
            touchMode = { TouchMode.Trackpad },
            layout = { currentLayout },
            cursor = cursor,
            pinch = NoPinch,
            edges = NoEdges,
            feedback = feedback,
            currentLongPressMillis = { currentLongPressMillis },
            onThreeFingerSwipeUp = { model.toggleWidgets() },
            deck = pointer,
            onLongPress = { haptics.performHapticFeedback(HapticFeedbackType.LongPress) },
            onInput = { currentSend(it) },
        )

    // This device's keyboard. The view is there for a hardware keyboard too, whatever the panel is.
    var textInput by remember { mutableStateOf<RemoteTextInputView?>(null) }
    var composingText by remember { mutableStateOf("") }
    val sink = rememberStageTextSink(model) { composingText = it }
    var isTyping by rememberSaveable { mutableStateOf(false) }
    val isKeyboardShown = WindowInsets.ime.getBottom(density) > WindowInsets.navigationBars.getBottom(density)
    val hideKeyboard = { context.getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(textInput?.windowToken, 0) }
    // A message over the panel whose buttons the keyboard would cover (W-136), or the widgets: the keyboard goes, and comes back
    // after a message.
    val isInputStopped = snapshot?.windowStatuses?.any { it.windowId == windowId && it.stopsInput } == true
    val areWidgetsShown = model.widgetOverlayServerId != null
    LaunchedEffect(isInputStopped, areWidgetsShown) {
        if (isInputStopped || areWidgetsShown) hideKeyboard() else if (isTyping) textInput?.showKeyboard()
    }
    val input = StageInputState(StageHalves.CONTROLS, isTyping, model.showsVirtualGamepad, returnsToTyping = false)
    val panel = DeckPanel.of(stageInputPanel(input))
    val pressInput: (StageInputButton) -> Unit = { button ->
        val next = stageInputPressing(input, button)
        model.releaseScreenKeys()
        if (model.showsVirtualGamepad != next.showsGamepad) model.chooseShowsVirtualGamepad(next.showsGamepad)
        isTyping = next.isTyping
        if (isTyping) { if (!isInputStopped) textInput?.showKeyboard() } else hideKeyboard()
    }
    val isWideScreen = LocalConfiguration.current.screenWidthDp >= CONTROLS_WIDE_DP
    val manageKeyPalette = {
        if (isWideScreen) {
            model.openSettingsOverStage(toKeyPalette = true)
        } else {
            model.leaveStage()
            model.openSettings(toKeyPalette = true)
        }
    }

    Box(modifier = Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
        BoxWithConstraints(modifier = Modifier.fillMaxSize().imePadding()) {
            val isNarrow = maxWidth < CONTROLS_WIDE_DP.dp
            val panelsAndPalette: @Composable RowScope.() -> Unit = {
                StageInputButtons(input, stageInputButtons(true, 0.0), hasKeyboard = !isNarrow, onPress = pressInput)
                PaletteMenu(model, isKeyboardShown = true, canFloat = false, onManage = manageKeyPalette) { open ->
                    MenuCap(onClick = open) {
                        Icon(Icons.Filled.Tune, contentDescription = stringResource(R.string.palette_key_presets), tint = MaterialTheme.brand.brand)
                    }
                }
                Row(
                    modifier = Modifier.weight(1f).paletteScroll().padding(start = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) { PaletteKeys(model, isEnabled = !isInputStopped) }
            }
            Column(modifier = Modifier.fillMaxSize()) {
                BrandContent {
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        IconButton(onClick = { model.leaveControlsOnly() }, modifier = Modifier.size(48.dp)) {
                            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = stringResource(R.string.leave_controls_only))
                        }
                        ControlTarget(model, windowId, if (isNarrow) Modifier.weight(1f) else Modifier.widthIn(max = 260.dp))
                        ControlButtons(model, windowId, canDrawKeyboard = !isNarrow, manageKeyPalette, pressInput)
                        if (!isNarrow) panelsAndPalette()
                    }
                    if (isNarrow) {
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 2.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            content = panelsAndPalette,
                        )
                    }
                }
                Box(modifier = Modifier.fillMaxWidth().weight(1f).padding(top = 6.dp)) {
                    if (windowId != null) {
                        when (panel) {
                            DeckPanel.Keyboard ->
                                if (isNarrow) DeckTrackpadPanel(pointer, trackpad, Modifier.fillMaxSize()) else DeckKeyboardPanel(model, pointer, trackpad)
                            DeckPanel.Gamepad -> Box(Modifier.fillMaxSize().background(Color(0xFF1C1C1E))) {
                                VirtualGamepadOverlay(model, bottomInsetDp = 0f, hasOwnArea = true)
                            }
                            DeckPanel.Text -> Column(Modifier.fillMaxSize()) {
                                DeckTextPanel(composingText, isKeyboardShown) { if (isKeyboardShown) hideKeyboard() else textInput?.showKeyboard() }
                                DeckTrackpadPanel(pointer, trackpad, Modifier.fillMaxWidth().weight(1f))
                            }
                        }
                        StageStatus(model, windowId)
                        StageTransfers(model, windowId)
                    } else {
                        ControlsWaiting(model)
                    }
                    if (model.isTakingPicture) TakingPictureOverlay(onCancel = { model.cancelPicture() })
                }
            }
        }
        AndroidView(
            modifier = Modifier.size(1.dp).align(Alignment.BottomStart),
            // No logging callback, as on the stage: what is typed (a password too) must not reach logcat.
            factory = { viewContext ->
                RemoteTextInputView(viewContext, onEvent = {}, sink = sink).also {
                    textInput = it
                    it.requestFocus()
                }
            },
        )
        WidgetOverlay(model)
    }
}

/** Whether fingers are on the trackpad now (read by the cursor's follower, not drawn). */
private class TrackpadFingers {
    var areDown = false
}

/** Puts the trackpad's cursor where the server's pointer is, moved there by its own mouse or by another client. */
@Composable
private fun CursorFollower(model: ClientViewModel, cursor: StageCursor, pointer: DeckPointer, fingers: TrackpadFingers, windowId: UInt?) {
    val remote = model.stagePointer()?.takeIf { it.windowId == windowId }
    LaunchedEffect(remote, cursor) {
        if (remote == null || fingers.areDown || pointer.button != null) return@LaunchedEffect
        cursor.take(remote.x, remote.y)
        model.notePointer(cursor.x, cursor.y)
    }
}

/** The remote app's menus, paste, and the window's options. */
@Composable
private fun ControlButtons(model: ClientViewModel, windowId: UInt?, canDrawKeyboard: Boolean, onManagePresets: () -> Unit, onInput: (StageInputButton) -> Unit) {
    var isMenuOpen by remember { mutableStateOf(false) }
    var isOptionsOpen by remember { mutableStateOf(false) }
    IconButton(onClick = { isMenuOpen = true; model.requestMenuBar() }, enabled = model.hasMenu(), modifier = Modifier.size(48.dp)) {
        Icon(Icons.Filled.Menu, contentDescription = stringResource(R.string.menus_title))
    }
    if (model.settings?.sharesClipboard == true) {
        IconButton(onClick = { model.pasteClipboard() }, enabled = windowId != null, modifier = Modifier.size(48.dp)) {
            Icon(Icons.Filled.ContentPaste, contentDescription = stringResource(R.string.stage_paste))
        }
    }
    Box {
        IconButton(onClick = { isOptionsOpen = true }, modifier = Modifier.size(48.dp)) {
            Icon(Icons.Filled.MoreVert, contentDescription = stringResource(R.string.window_options))
        }
        StageOptionsMenu(
            model = model,
            windowId = windowId,
            window = model.snapshot?.windows?.onStage(windowId),
            isOpen = isOptionsOpen,
            onDismiss = { isOptionsOpen = false },
            onHide = {},
            canResetZoom = false,
            onResetZoom = {},
            onManagePresets = onManagePresets,
            onInput = onInput,
            isInDeck = true,
            canDrawKeyboard = canDrawKeyboard,
        )
    }
    if (isMenuOpen) RemoteMenuSheet(model, onDismiss = { isMenuOpen = false })
}

/**
 * What the controls work on (the iPad's `ControlTargetMenu`): what another device shows, or the entire screen without one
 * (Automatic), or a window or screen chosen here.
 */
@Composable
private fun ControlTarget(model: ClientViewModel, windowId: UInt?, modifier: Modifier) {
    val snapshot = model.snapshot
    var isOpen by remember { mutableStateOf(false) }
    val chosen = snapshot?.controls?.chosenWindow
    val automatic = stringResource(R.string.layout_automatic)
    val current = snapshot?.windows?.onStage(windowId)
    val title = current?.let { it.title.ifBlank { it.appName } } ?: stringResource(R.string.controls_only)
    val subtitle = listOfNotNull(if (chosen == null) automatic else current?.appName, snapshot?.serverName?.ifEmpty { null }).joinToString(" — ")
    val label = stringResource(R.string.window_to_control) + ": $title — $subtitle"
    Box(modifier) {
        Row(
            modifier = Modifier
                .heightIn(min = 48.dp)
                .clip(BrandShapes.Medium)
                .clickable(role = Role.Button, enabled = snapshot?.state is ConnectionState.Connected) { isOpen = true }
                .semantics { contentDescription = label }
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Column(modifier = Modifier.weight(1f, fill = false)) {
                Text(
                    title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold,
                    color = MaterialTheme.colorScheme.onSurface, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Text(
                    subtitle, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
            Icon(Icons.Filled.KeyboardArrowDown, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        DropdownMenu(expanded = isOpen, onDismissRequest = { isOpen = false }) {
            @Composable
            fun row(name: String, icon: ImageVector, id: UInt?) = DropdownMenuItem(
                text = { Text(name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                leadingIcon = { Icon(if (chosen == id) Icons.Filled.Check else icon, contentDescription = null) },
                onClick = {
                    isOpen = false
                    model.chooseControlled(id)
                },
            )
            row(automatic, Icons.Filled.AutoAwesome, null)
            // A dialog or a settings window is reached through its window, so it is none to choose.
            val dialogs = snapshot?.dialogs.orEmpty().map { it.windowId }
            val (displays, windows) = snapshot?.windows.orEmpty()
                .filter { it.isListed && it.parentWindowId == null && it.windowId !in dialogs }.partition { it.isDisplay }
            fun nameOf(window: WindowSummary) = if (window.title.isBlank()) window.appName else "${window.title} — ${window.appName}"
            if (displays.isNotEmpty()) HorizontalDivider()
            displays.forEach { row(nameOf(it), Icons.Filled.Monitor, it.windowId) }
            if (windows.isNotEmpty()) HorizontalDivider()
            windows.forEach { row(nameOf(it), WindowsIcon, it.windowId) }
        }
    }
}

/** There is no window yet: the connection is being made again, something failed, or its stream is on the way. */
@Composable
private fun BoxScope.ControlsWaiting(model: ClientViewModel) {
    val snapshot = model.snapshot
    val text = (snapshot?.state as? ConnectionState.Reconnecting)?.let { stringResource(R.string.reconnecting_progress, it.attempt.toInt()) }
        ?: snapshot?.lastError
    if (text == null) {
        CircularProgressIndicator(Modifier.align(Alignment.Center))
        return
    }
    Text(
        text,
        color = MaterialTheme.colorScheme.onSurface,
        modifier = Modifier.align(Alignment.Center).padding(24.dp).background(MaterialTheme.colorScheme.surface, BrandShapes.Card).padding(24.dp),
    )
}
