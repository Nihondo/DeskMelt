package com.dmng.deskmelt.android

import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.compose.ui.input.pointer.pointerHoverIcon
import androidx.compose.ui.input.pointer.PointerIcon
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.foundation.Image
import android.graphics.BitmapFactory
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import androidx.compose.foundation.Canvas
import uniffi.dm_android.StageInputButton
import uniffi.dm_android.StageInputState
import uniffi.dm_android.StageHalves
import uniffi.dm_android.floatingPalettePosition
import uniffi.dm_android.floatingPaletteCenter
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.Role
import android.os.SystemClock
import androidx.compose.ui.draw.alpha
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.DropdownMenu
import androidx.compose.material.icons.automirrored.filled.MenuOpen
import androidx.compose.material.icons.filled.AdsClick
import androidx.compose.material.icons.filled.ArrowCircleDown
import androidx.compose.material.icons.filled.ArrowCircleLeft
import androidx.compose.material.icons.filled.ArrowCircleRight
import androidx.compose.material.icons.filled.ArrowCircleUp
import androidx.compose.material.icons.filled.Mouse
import androidx.compose.material.icons.automirrored.filled.ListAlt
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material3.IconButton
import uniffi.dm_android.stageCanSplit
import uniffi.dm_android.stageInputMoved
import uniffi.dm_android.stageInputPanel
import uniffi.dm_android.stageInputPressing
import uniffi.dm_android.stageSplit
import uniffi.dm_android.stageSplitDefaultShare
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.KeyboardHide
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.Icons
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.clickable
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.round
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.PopupProperties
import androidx.compose.ui.platform.LocalConfiguration
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.dm_android.ModifierCap
import uniffi.dm_android.MouseCap
import uniffi.dm_android.Pair
import uniffi.dm_android.StageInput
import uniffi.dm_android.StageRect
import uniffi.dm_android.StatisticsCorner
import uniffi.dm_android.ViewFrame
import uniffi.dm_android.dialogRect
import kotlin.math.roundToInt
import kotlin.math.roundToLong

/** The key palette's height (dp). */
private const val PALETTE_BAR_DP = 48

/** A held key repeats after this long, and then at this interval (the Mac's own are about 500 and 35 ms). */
private const val REPEAT_DELAY_MILLIS = 500L
private const val REPEAT_INTERVAL_MILLIS = 35L

/** How long the map of a zoomed-in video stays after the video last moved. */
private const val MAP_SHOWN_MILLIS = 2500L

/**
 * The stage (A-03): one remote window on the screen. The Rust decoder draws on [SurfaceView]. In fit mode the window is
 * asked to take the stage's size and is shown in its own aspect ratio where it cannot (black bars); in keep mode it stays
 * as it is and pinching zooms it, a small map ([StageMap]) moves the visible part. The software keyboard does not resize
 * the stage: the video moves up to keep the text caret in sight. Only the docked key palette's room comes off the stage's
 * bottom while the bar is docked (A-52), keyboard or not. Touches become pointer input ([stageGestures]); the soft
 * keyboard (opened from the toolbar) becomes text and key events.
 */
@Composable
fun StageScreen(model: ClientViewModel) {
    val windowId = model.stageWindowId ?: return
    // Windows of two servers can have the same id: what belongs to a window is kept by server and id.
    val serverId = model.stageServerId
    val density = LocalDensity.current
    val context = LocalContext.current
    var textInput by remember { mutableStateOf<RemoteTextInputView?>(null) }
    val hasStream = model.snapshot?.video?.stream != null
    var stageSize by remember { mutableStateOf(IntSize.Zero) }
    val windowSize = model.snapshot?.windowSizes?.firstOrNull { it.windowId == windowId }
    // A display or a dialog is shown as it is, whatever the mode.
    val keeps = if (windowSize != null) !windowSize.isFit else model.keepsWindowSize
    val stageView = remember(serverId, windowId) { StageView() }
    val viewport = stageView.viewport
    val stageWidthDp = stageSize.width / density.density.toDouble()
    val stageHeightDp = stageSize.height / density.density.toDouble()

    // Where the video is on the stage (dp → px), for the surface, the touches and the trackpad's cursor.
    val frame = stageView.frame
    // In Picture in Picture (A-79) the whole window, whatever part of it the stage was zoomed in to; the view stays as it is
    // for the way back.
    val isInPictureInPicture = model.isInPictureInPicture
    val content = if (isInPictureInPicture) {
        wholePictureRect(windowSize?.width ?: 0.0, windowSize?.height ?: 0.0, stageSize.width, stageSize.height)
    } else {
        StageRect(
            (frame.left * density.density).roundToInt(),
            (frame.top * density.density).roundToInt(),
            (frame.width * density.density).roundToInt().coerceAtLeast(1),
            (frame.height * density.density).roundToInt().coerceAtLeast(1),
        )
    }
    // Where the picture is on the screen, for the system's animation into Picture in Picture.
    var stageOrigin by remember { mutableStateOf(IntOffset.Zero) }
    LaunchedEffect(windowSize?.width, windowSize?.height, hasStream, content, stageOrigin, stageSize, isInPictureInPicture) {
        model.watchedPicture = if (windowSize == null || !hasStream) {
            // A window whose stream is being made again keeps its place.
            model.watchedPicture?.takeIf { isInPictureInPicture }
        } else {
            val place = android.graphics.Rect(content.left, content.top, content.left + content.width, content.top + content.height)
            val isVisible = place.intersect(0, 0, stageSize.width, stageSize.height)
            place.offset(stageOrigin.x, stageOrigin.y)
            WatchedPicture(windowSize.width, windowSize.height, place.takeIf { isVisible && !isInPictureInPicture })
        }
    }
    DisposableEffect(Unit) { onDispose { model.watchedPicture = null } }
    val layout = StageLayout(
        content = content,
        remotePointsPerPixel = if (windowSize != null && content.width > 0) windowSize.width / content.width else 1.0 / density.density,
        density = density.density,
    )
    val currentLayout by rememberUpdatedState(layout)
    // The software keyboard: the video moves up so that the text caret (or else where the pointer last was) stays above it.
    val imeBottom = WindowInsets.ime.getBottom(density)
    val navigationBottom = WindowInsets.navigationBars.getBottom(density)
    val keyboardPx = (imeBottom - navigationBottom).coerceAtLeast(0)
    // The docked bar (A-52, as the iPad's text mode bar, I-52): it comes with the keyboard and stays when the keyboard is put
    // away (Back too), until the toolbar's keyboard button takes both away. While it is docked the stage keeps its room under
    // the window, keyboard or not: with the keyboard put away the whole window is above the bar, and the keyboard then covers
    // that room without resizing the window. The bar holds the key palette, unless the app's bar floats (A-18c): that one is
    // drawn over the picture and plays no part in where the picture goes, and the docked bar keeps only its keyboard key.
    // An empty custom preset still needs its menu, to choose another preset or stop floating the bar.
    var isPaletteDocked by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(keyboardPx > 0) { if (keyboardPx > 0) isPaletteDocked = true }
    val isFloatingPaletteShown = model.paletteIsFloating
    // From the stage's bottom (above the bar's room): the keyboard covers the room, and the bar on it covers as much again.
    // In two halves it covers the lower one, which goes up over the window as far as its buttons and its text row would be hidden
    // (the iPad's `StageView.lift`); the panel is the game pad's where the app shows one, as over the window.
    var areaSize by remember { mutableStateOf(IntSize.Zero) }
    var draggedShare by remember { mutableStateOf<Double?>(null) }
    val areaWidthDp = areaSize.width / density.density.toDouble()
    val areaHeightDp = areaSize.height / density.density.toDouble()
    val canSplit = stageCanSplit(areaWidthDp, areaHeightDp)
    SideEffect { if (!isInPictureInPicture) model.canSplitStage = canSplit }
    val upperShare = draggedShare ?: model.settings?.stageSplitShare ?: stageSplitDefaultShare()
    val deck = if (model.isSplitRequested && !isInPictureInPicture) stageSplit(areaWidthDp, areaHeightDp, upperShare) else null
    val isInDeck = deck != null
    // What the stage types, points and plays with, as its three buttons see it (`stage_input_state`).
    var returnsToDeviceKeyboard by rememberSaveable { mutableStateOf(false) }
    val stageLayout = if (isInDeck) StageHalves.SPLIT else StageHalves.WHOLE
    val inputIn = { layout: StageHalves -> StageInputState(layout, isPaletteDocked, model.showsVirtualGamepad, returnsToDeviceKeyboard) }
    val input = inputIn(stageLayout)
    val deckPanel = DeckPanel.of(stageInputPanel(input))
    val deckLiftDp = if (deck != null && deckPanel == DeckPanel.Text && keyboardPx > 0) {
        (DECK_TEXT_PANEL_DP - (deck.lowerHeight.toFloat() - keyboardPx / density.density)).coerceIn(0f, deck.upperHeight.toFloat())
    } else {
        0f
    }
    val obscuredPx = if (isInPictureInPicture) 0 else if (deck != null) (deckLiftDp * density.density).roundToInt() else keyboardPx
    // The dialogs over this window (A-35): each is a surface of its own placed over the picture, and the touches over it go to it.
    // They stay above what the keyboard and the key palette cover, as on the iPad (`StageView.dialogFrame`'s `visible`).
    // Before the stage has its size there is no room to place them in.
    val dialogPlacements = if (windowSize != null && stageSize.height > 0 && !isInPictureInPicture) {
        val roomHeight = (stageSize.height - obscuredPx).coerceAtLeast(1)
        model.stageDialogs().mapNotNull { info ->
            dialogRect(info, windowSize.width, content, stageSize.width, roomHeight)?.let { DialogPlacement(info.windowId, it) }
        }
    } else {
        emptyList()
    }
    val currentDialogs by rememberUpdatedState(dialogPlacements)
    val currentContent by rememberUpdatedState(content)
    val dialogRouter = remember(serverId, windowId) { DialogRouter() }
    // An attached mouse (A-37): its pointer is the server's cursor, drawn where it points; the system's is hidden meanwhile.
    val mouse = remember(serverId, windowId) { StageMouse() }
    val cursorRevision = model.snapshot?.cursorRevision
    val cursorSprite = remember(serverId, windowId, cursorRevision) { model.cursorSprite(windowId) }
    val cursorBitmap = remember(cursorSprite) { cursorSprite?.let { BitmapFactory.decodeByteArray(it.png, 0, it.png.size)?.asImageBitmap() } }
    val hidesSystemPointer = cursorBitmap != null && mouse.position != null
    val noPointer = remember { PointerIcon(android.view.PointerIcon.getSystemIcon(context, android.view.PointerIcon.TYPE_NULL)) }
    // A dialog's surface by server and window id (the stage stays composed when it moves to another server's window).
    val dialogViews = remember { mutableMapOf<kotlin.Pair<String, UInt>, SurfaceView>() }
    val dialogServerId = serverId.orEmpty()
    // The trackpad in the lower half needs the cursor, whatever the app's touch mode is.
    val mode = if (isInDeck && deckPanel == DeckPanel.Keyboard) TouchMode.Trackpad else model.touchMode
    val currentMode by rememberUpdatedState(mode)
    // The cursor of the trackpad mode starts in the middle again whenever the mode changes.
    val cursor = remember(serverId, windowId, mode) { StageCursor() }
    // It goes over the dialogs too, also where they reach outside the window (A-68): their rectangles as shares of the
    // picture, one pixel short on the right and at the bottom, which `DialogRouter.hit` does not count as the dialog's, and
    // half a pixel inside on the left and at the top, so that rounding keeps the cursor on the dialog (F16).
    SideEffect {
        val areas = if (mode != TouchMode.Trackpad || content.width <= 0 || content.height <= 0) {
            emptyList()
        } else {
            dialogPlacements.filter { it.rect.width > 2 && it.rect.height > 2 }.flatMap {
                listOf(
                    (it.rect.left - content.left + 0.5) / content.width,
                    (it.rect.top - content.top + 0.5) / content.height,
                    (it.rect.width - 1.5) / content.width,
                    (it.rect.height - 1.5) / content.height,
                )
            }
        }
        cursor.setAreas(areas)
    }
    val haptics = LocalHapticFeedback.current
    val feedback = remember(serverId, windowId) { StageFeedback() }
    // The settings' long press time (I-36); the gesture reads it when a finger goes down, the ring fills up in it.
    val longPressMillis = model.settings?.let { (it.longPressDuration * 1000).roundToLong() } ?: DEFAULT_LONG_PRESS_MILLIS
    val currentLongPressMillis by rememberUpdatedState(longPressMillis)
    val pinch = remember(stageView) {
        object : StagePinch {
            override fun isEnabled() = true

            override fun begin(xDp: Double, yDp: Double) = viewport.beginPinch(xDp, yDp)

            override fun update(scale: Double, xDp: Double, yDp: Double) {
                viewport.pinch(scale, xDp, yDp)
                stageView.refresh(isMovedByUser = true)
            }

            override fun end() = viewport.endPinch()
        }
    }

    val edges = remember(stageView) {
        object : StageEdges {
            // The settings switch the edge scroll off (the view then only moves by hand).
            override fun velocity(x: Double, y: Double) =
                if (model.settings?.trackpadEdgeScroll == false) Pair(0.0, 0.0) else viewport.edgeVelocity(x, y)

            override fun held(x: Double, y: Double) = viewport.clampedCursor(x, y)

            override fun scroll(dx: Double, dy: Double): Pair {
                val share = viewport.scrollForEdge(dx, dy)
                stageView.refresh(isMovedByUser = true)
                return share
            }
        }
    }

    // The stage's and the window's sizes, and the mode: where the video goes. Also when another window is put on the stage
    // (`stageView` is new then): two windows fitted to the stage have the same sizes, so nothing else would change, and the
    // new view would never be told where the video goes (the picture was decoded and not seen, 1x1).
    LaunchedEffect(stageView, stageSize, windowSize?.width, windowSize?.height, keeps, isInPictureInPicture) {
        if (stageSize.width == 0 || stageSize.height == 0 || isInPictureInPicture) return@LaunchedEffect
        viewport.setKeepsSize(keeps)
        viewport.setSizes(stageWidthDp, stageHeightDp, windowSize?.width ?: stageWidthDp, windowSize?.height ?: stageHeightDp)
        stageView.refresh()
        model.debugZoom?.takeIf { keeps && windowSize != null }?.let { zoom ->
            // The same as a pinch around the stage's middle, from the zoom that shows the whole window.
            model.debugZoom = null
            viewport.beginPinch(stageWidthDp / 2, stageHeightDp / 2)
            viewport.pinch(zoom / viewport.zoom(), stageWidthDp / 2, stageHeightDp / 2)
            viewport.endPinch()
            stageView.refresh(isMovedByUser = true)
        }
    }

    LaunchedEffect(serverId, windowId, hasStream) { model.refreshPalette() }
    // The stage's hints (A-53, the iPad's `StageView.offerHints`): the stage's first, once a window shows; the key palette's when
    // a palette with keys is on the stage. Each waits while the tutorial, another hint, the settings over the stage or the
    // gesture list is up (the stage stays composed under them), and "Show Hints Again" offers them again.
    val isPaletteShown = model.paletteIsFloating || isPaletteDocked
    LaunchedEffect(
        hasStream, isPaletteShown, model.stageHint, model.isWelcomeShown, model.isSettingsOverStage, model.isShortcutSheetShown,
        model.hasSeenHints,
    ) {
        if (!hasStream || model.stageHint != null || model.isWelcomeShown || model.isSettingsOverStage || model.isShortcutSheetShown) {
            return@LaunchedEffect
        }
        model.offerHint(uniffi.dm_android.OnboardingEvent.STAGE_OPENED)
        if (model.stageHint == null && isPaletteShown) model.offerHint(uniffi.dm_android.OnboardingEvent.KEY_PALETTE_SHOWN)
    }
    val caret = model.snapshot?.carets?.firstOrNull { it.windowId == windowId }
    val lastPointer = model.lastPointer
    LaunchedEffect(obscuredPx, caret, lastPointer, stageSize, hasStream, isInPictureInPicture) {
        if (stageSize.width == 0 || isInPictureInPicture) return@LaunchedEffect
        viewport.setObscuredBottom(obscuredPx / density.density.toDouble())
        model.setCaretTracking(obscuredPx > 0)
        val moved = viewport.updateKeyboardShift(caret?.let { ViewFrame(it.left, it.top, it.width, it.height) }, lastPointer)
        stageView.refresh(isMovedByUser = moved)
    }

    // A window whose stream came back after a reconnect may have another size (A-27): fit mode asks for the stage's again.
    val rebindSeq = model.snapshot?.rebindSeq ?: 0u
    LaunchedEffect(rebindSeq) { if (rebindSeq != 0u) model.refitStage() }

    // The server brings the window to the front, and fits it to the stage, once its stream is up. "Up" is the window's own
    // entry in the sizes (made when its stream starts, gone when it ends), which is what the fit needs: `hasStream` is about
    // whatever the stage decodes, and going from one window's stream to the next between two snapshots it never looked
    // false, so a window opened after another was never fitted (2026-11-30).
    val isWindowUp = windowSize != null
    LaunchedEffect(serverId, windowId, isWindowUp) {
        if (isWindowUp) {
            model.requestMenuBar()
            model.focusStage()
            model.runDebugKeyBurst()
        }
    }

    // What the software keyboard is composing now (A-25): the remote window has not seen it, and the view that holds it has
    // no picture, so the stage shows it above the keyboard.
    var composingText by remember { mutableStateOf("") }
    val sink = rememberStageTextSink(model) { composingText = it }

    var isBarHidden by rememberSaveable { mutableStateOf(false) }
    // From the keyboard's inset, not from the taps on the button: Back closes the keyboard too.
    val isKeyboardShown = keyboardPx > 0
    val hideKeyboard = { context.getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(textInput?.windowToken, 0) }
    // The server's widgets cover the stage: the software keyboard, which would type behind them, goes (A-67).
    val areWidgetsShown = model.widgetOverlayServerId != null
    LaunchedEffect(areWidgetsShown) { if (areWidgetsShown) hideKeyboard() }
    // A message over the window whose buttons the keyboard would cover (W-136): the keyboard goes, and comes back after it,
    // also when it was asked for meanwhile. The docked bar stays, as on the iPad (`StageView.isInputStopped`).
    val isInputStopped = model.snapshot?.windowStatuses?.any { it.windowId == windowId && it.stopsInput } == true
    var bringsKeyboardBack by remember { mutableStateOf(false) }
    LaunchedEffect(isInputStopped) {
        if (isInputStopped) {
            if (isKeyboardShown) bringsKeyboardBack = true
            hideKeyboard()
        } else if (bringsKeyboardBack) {
            bringsKeyboardBack = false
            textInput?.showKeyboard()
        }
    }
    val showKeyboard = { if (isInputStopped) bringsKeyboardBack = true else textInput?.showKeyboard() }
    val isWideScreen = LocalConfiguration.current.screenWidthDp >= 600
    val manageKeyPalette = {
        if (isWideScreen) {
            model.openSettingsOverStage(toKeyPalette = true)
        } else {
            model.leaveStage()
            model.openSettings(toKeyPalette = true)
        }
    }
    val openDeviceKeyboard = {
        isPaletteDocked = true
        showKeyboard()
    }
    val closeDeviceKeyboard = {
        isPaletteDocked = false
        bringsKeyboardBack = false
        hideKeyboard()
        // Locked modifiers are let go when no palette is left (the iPad's `WindowStage.keyInputMode`).
        if (!model.paletteIsFloating) model.releaseKeys()
    }
    val takeInput = { next: StageInputState ->
        returnsToDeviceKeyboard = next.returnsToTyping
        if (model.showsVirtualGamepad != next.showsGamepad) model.chooseShowsVirtualGamepad(next.showsGamepad)
        if (next.isTyping != isPaletteDocked) { if (next.isTyping) openDeviceKeyboard() else closeDeviceKeyboard() }
    }
    // One of the three buttons, or the menu's row "Handheld Mode" (the iPad's `WindowStage.press`).
    val pressInput: (StageInputButton) -> Unit = { button ->
        val old = inputIn(stageLayout)
        val next = stageInputPressing(old, button)
        if (next != old) {
            model.releaseScreenKeys()
            if (next.layout != old.layout) model.isSplitRequested = next.layout == StageHalves.SPLIT
            takeInput(next)
        }
    }
    // A device that types with its own keyboard comes into the two halves with the one drawn there, and has its own again when it
    // leaves them (the iPad's `WindowStage.isDeckShown`).
    var wasInDeck by rememberSaveable { mutableStateOf(false) }
    // Turning the device makes this screen again, without a size at first: that is not leaving the two halves.
    val isAreaKnown = areaSize != IntSize.Zero
    LaunchedEffect(isInDeck, isAreaKnown, isInPictureInPicture) {
        if (!isAreaKnown || isInDeck == wasInDeck || isInPictureInPicture) return@LaunchedEffect
        // A button that opened or left them has done this already, which changes nothing then.
        takeInput(stageInputMoved(inputIn(if (wasInDeck) StageHalves.SPLIT else StageHalves.WHOLE), stageLayout))
        wasInDeck = isInDeck
    }
    val deckPointer = remember(cursor) { DeckPointer(cursor) }
    val sendStageInput = { input: StageInput ->
        val (target, routed) = dialogRouter.route(input, currentContent, currentDialogs)
        model.sendInput(target ?: windowId, serverId, routed)
    }
    SideEffect {
        deckPointer.metaState = { model.screenPointerMetaState() }
        deckPointer.layout = { currentLayout }
        deckPointer.send = sendStageInput
    }
    // The stage, with the server's widgets over all of it, the bars too (A-66).
    Box(modifier = Modifier.fillMaxSize()) {
    Column(modifier = Modifier.fillMaxSize().background(Color.Black).onSizeChanged { areaSize = it }) {
    if (!isBarHidden && !isInDeck && !isInPictureInPicture) {
        StageToolbar(
            model = model,
            windowId = windowId,
            // The keyboard button is on while the docked bar is there, keyboard shown or not (A-52): they come and go together.
            input = input,
            onInput = pressInput,
            onHide = { isBarHidden = true },
            onManagePresets = manageKeyPalette,
            canResetZoom = { viewport.canResetZoom() },
            onResetZoom = {
                viewport.resetZoom()
                stageView.refresh(isMovedByUser = true)
            },
        )
    }
    // The stage and, while the bar is docked, the bar's room under it; the bar is drawn over both (it rides on the keyboard).
    Box(modifier = Modifier.weight(1f).fillMaxWidth()) {
    Column(modifier = Modifier.fillMaxSize()) {
    Box(
        // In the upper half: the same view as in one piece, so that the picture's surface stays.
        modifier = (if (deck != null) Modifier.height(deck.upperHeight.dp) else Modifier.weight(1f))
            .fillMaxWidth()
            .background(Color.Black)
            .clipToBounds()
            // Any touch shows the map again, and is not consumed: the gestures below see it too.
            .pointerInput(stageView) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    stageView.touched()
                    model.forgetStagePointer()
                }
            }
            .onGloballyPositioned { stageOrigin = it.positionInWindow().round() }
            .onSizeChanged { size ->
                stageSize = size
                model.resizeStage(size.width / density.density, size.height / density.density)
            }
            .pointerHoverIcon(if (hidesSystemPointer) noPointer else PointerIcon.Default)
            .stageGestures(
                touchMode = { currentMode },
                layout = { currentLayout },
                cursor = cursor,
                pinch = pinch,
                edges = edges,
                feedback = feedback,
                currentLongPressMillis = { currentLongPressMillis },
                onThreeFingerSwipeUp = { model.toggleWidgets() },
                onLongPress = { haptics.performHapticFeedback(HapticFeedbackType.LongPress) },
            ) { input ->
                val (target, routed) = dialogRouter.route(input, currentContent, currentDialogs)
                model.sendInput(target ?: windowId, serverId, routed)
            }
            // After the gestures: the mouse's events reach this first and are consumed, so the finger gestures never see them.
            .stageMouse(mouse, model.logsKeyTimings, { currentLayout }) { input ->
                model.forgetStagePointer()
                val (target, routed) = dialogRouter.route(input, currentContent, currentDialogs)
                model.sendInput(target ?: windowId, serverId, routed)
            },
    ) {
        // The surface sits in a plain FrameLayout and is placed with margins: Compose's own offsets are applied again to a
        // SurfaceView that reaches beyond its parent (a zoomed video), which showed the wrong part of the picture.
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { viewContext ->
                FrameLayout(viewContext).also { container ->
                    container.clipChildren = true
                    val view = SurfaceView(viewContext)
                    view.holder.addCallback(object : SurfaceHolder.Callback {
                        override fun surfaceCreated(holder: SurfaceHolder) {
                            model.attachSurface(holder.surface)
                        }

                        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit

                        override fun surfaceDestroyed(holder: SurfaceHolder) {
                            model.detachSurface()
                        }
                    })
                    container.addView(view, FrameLayout.LayoutParams(1, 1))
                }
            },
            update = { container ->
                val view = container.getChildAt(0)
                val params = view.layoutParams as FrameLayout.LayoutParams
                if (params.width != content.width || params.height != content.height ||
                    params.leftMargin != content.left || params.topMargin != content.top
                ) {
                    params.width = content.width
                    params.height = content.height
                    params.leftMargin = content.left
                    params.topMargin = content.top
                    view.layoutParams = params
                }
                // One surface per dialog, on top of the window's, in the order the dialogs opened.
                val wanted = dialogPlacements.associateBy { dialogServerId to it.windowId }
                dialogViews.keys.filter { it !in wanted }.forEach { key -> dialogViews.remove(key)?.let { container.removeView(it) } }
                wanted.forEach { (key, placement) ->
                    val (owner, id) = key
                    val dialogView = dialogViews.getOrPut(key) {
                        SurfaceView(container.context).also { created ->
                            created.holder.addCallback(object : SurfaceHolder.Callback {
                                override fun surfaceCreated(holder: SurfaceHolder) = model.attachDialogSurface(owner, id, holder.surface)
                                override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit
                                override fun surfaceDestroyed(holder: SurfaceHolder) = model.detachDialogSurface(owner, id)
                            })
                            // Two surface views in one parent have no defined order unless asked: the dialog is above the window.
                            created.setZOrderMediaOverlay(true)
                            container.addView(created, FrameLayout.LayoutParams(1, 1))
                        }
                    }
                    val dialogParams = dialogView.layoutParams as FrameLayout.LayoutParams
                    val rect = placement.rect
                    if (dialogParams.width != rect.width || dialogParams.height != rect.height ||
                        dialogParams.leftMargin != rect.left || dialogParams.topMargin != rect.top
                    ) {
                        dialogParams.width = rect.width
                        dialogParams.height = rect.height
                        dialogParams.leftMargin = rect.left
                        dialogParams.topMargin = rect.top
                        dialogView.layoutParams = dialogParams
                    }
                }
            },
        )
        // A thin outline, so that a dialog stands out from the window under it.
        dialogPlacements.forEach { placement ->
            Box(
                Modifier
                    .offset { IntOffset(placement.rect.left, placement.rect.top) }
                    .size((placement.rect.width / density.density).dp, (placement.rect.height / density.density).dp)
                    .border(1.dp, Color.White.copy(alpha = 0.35f)),
            )
        }
        // The view that takes the keyboard's input: it has no picture, only the connection to the keyboard.
        AndroidView(
            modifier = Modifier.size(1.dp).align(Alignment.BottomStart),
            // No logging callback: what is typed here (a password too) must not reach logcat or the screen. Only the S-A5 test
            // box on the probe screen reports its input.
            factory = { viewContext ->
                RemoteTextInputView(viewContext, onEvent = {}, sink = sink).also {
                    textInput = it
                    it.requestFocus()
                }
            },
        )
        // Picture in Picture shows the picture and nothing over it.
        if (!isInPictureInPicture) {
        // Under a status the buttons are drawn once, above it (below).
        val hasWindowStatus = model.snapshot?.windowStatuses?.any { it.windowId == windowId } == true
        if (!hasWindowStatus) {
            model.snapshot?.windows?.onStage(windowId)?.let {
                RemoteWindowButtons(
                    model, it, content.left, content.top, content.width, content.height,
                    showsCloseArea = mode != TouchMode.Trackpad && dialogPlacements.isEmpty(),
                )
            }
        }
        // The server's cursor where the mouse points (the hot spot at the pointer), at the size the window is shown at: above
        // the window's buttons, which it would otherwise go under (A-65), and drawn above them again under a status (below).
        val pointer = mouse.position
        val mouseCursor: @Composable () -> Unit = {
            if (cursorSprite != null && cursorBitmap != null && pointer != null) {
                val pixelsPerPoint = 1f / layout.remotePointsPerPixel.toFloat().coerceAtLeast(1e-6f)
                Image(
                    bitmap = cursorBitmap,
                    contentDescription = null,
                    modifier = Modifier
                        .offset { IntOffset((pointer.x - cursorSprite.hotX * pixelsPerPoint).roundToInt(), (pointer.y - cursorSprite.hotY * pixelsPerPoint).roundToInt()) }
                        .size((cursorSprite.width * pixelsPerPoint / density.density).dp, (cursorSprite.height * pixelsPerPoint / density.density).dp),
                )
            }
        }
        if (!hasWindowStatus) mouseCursor()
        RemotePointerOverlay(model, stageView, cursor, mode, { currentLayout }, { currentDialogs }, cursorSprite, cursorBitmap)
        if (mode == TouchMode.Trackpad) {
            // The remote cursor is not drawn in the picture, so the trackpad's own is drawn over it.
            Canvas(modifier = Modifier.fillMaxSize()) {
                val origin = Offset(content.left + (cursor.x * content.width).toFloat(), content.top + (cursor.y * content.height).toFloat())
                val unit = density.density * 1.1f
                val arrow = Path().apply {
                    moveTo(0f, 0f)
                    lineTo(0f, 17f * unit)
                    lineTo(4.5f * unit, 13.5f * unit)
                    lineTo(8f * unit, 20f * unit)
                    lineTo(10.5f * unit, 19f * unit)
                    lineTo(7.2f * unit, 12.5f * unit)
                    lineTo(12.5f * unit, 12f * unit)
                    close()
                }
                translate(origin.x, origin.y) {
                    drawPath(arrow, Color.White)
                    drawPath(arrow, Color.Black, style = Stroke(width = 1.5f * density.density))
                }
            }
        }
        val statsCorner = model.settings?.statisticsCorner ?: StatisticsCorner.BOTTOM_LEADING
        val obscuredDp = obscuredPx / density.density
        PointerFeedbackRing(feedback, longPressMillis = longPressMillis)
        StageMap(stageView, obscuredDp = obscuredDp, statsCorner = statsCorner)
        if (isFloatingPaletteShown && !isInDeck) {
            FloatingPalette(
                model,
                areaWidthDp = stageWidthDp,
                areaHeightDp = stageHeightDp,
                keyboardDp = keyboardPx / density.density.toDouble(),
                isPaletteDocked = isPaletteDocked,
                onManage = manageKeyPalette,
            )
        }
        if (composingText.isNotEmpty() && !isInDeck) ComposingPill(composingText, bottomDp = obscuredDp)
        if (isBarHidden && !isInDeck) ToolbarHandle { isBarHidden = false }
        // The on-screen game pad over the window (A-38): under the palette, above the video, clear of the keyboard.
        if (model.showsVirtualGamepad && !isInDeck) VirtualGamepadOverlay(model, bottomInsetDp = (obscuredPx / density.density))
        StageStatus(model, windowId)
        // The status (reconnecting, locked) blocks the remote gestures, but the window's close button still stops viewing it,
        // as on the iPad: `closeFromButton` only stops viewing while the server cannot be reached. Above the status it was
        // out of reach (2026-11-30). The status takes every touch, so the close area is shown in trackpad mode too.
        if (hasWindowStatus) {
            model.snapshot?.windows?.onStage(windowId)?.let {
                RemoteWindowButtons(model, it, content.left, content.top, content.width, content.height, showsCloseArea = true, closeOnly = true)
            }
            mouseCursor()
        }
        StageTransfers(model, windowId)
        if (model.isTakingPicture) TakingPictureOverlay(onCancel = { model.cancelPicture() })
        // The statistics of the window, when the setting is on. The compact style has no text until the first second of the
        // stream has been measured: an empty pill is not drawn.
        val overlay = model.snapshot?.overlays?.firstOrNull { it.windowId == windowId }
        if (overlay != null && overlay.text.isNotEmpty() && model.settings?.showsStatistics == true) {
            StatisticsOverlay(overlay.text, overlay.severity, statsCorner, obscuredDp, model.settings?.detailedStatistics == true)
        }
        model.stageHint?.let { hint ->
            HintCard(
                hint,
                // As on the iPad, only the stage's own hint (the one that names the list) leads to it.
                onShowShortcuts = if (hint == "stage.firstOpen") {
                    {
                        model.dismissHint()
                        model.isShortcutSheetShown = true
                    }
                } else null,
                onDismiss = { model.dismissHint() },
                modifier = Modifier.align(Alignment.TopCenter).padding(16.dp),
            )
        }
        }
    }
    if (deck != null) {
        DeckGrip(
            share = upperShare,
            stageHeightDp = areaHeightDp,
            gripHeightDp = deck.lowerTop - deck.upperHeight,
            modifier = Modifier.offset(y = -deckLiftDp.dp).height((deck.lowerTop - deck.upperHeight).dp),
            onDrag = { draggedShare = it },
            onEnd = { share ->
                model.updateSettings { it.copy(stageSplitShare = share) }
                draggedShare = null
            },
        )
        Column(
            modifier = Modifier
                .offset(y = -deckLiftDp.dp)
                .fillMaxWidth()
                .height(deck.lowerHeight.dp)
                .background(MaterialTheme.colorScheme.background)
                // Over the window (lifted) its empty parts take the touches too.
                .pointerInput(Unit) {},
        ) {
            StageToolbar(
                model = model,
                windowId = windowId,
                input = input,
                onInput = pressInput,
                onHide = {},
                onManagePresets = manageKeyPalette,
                canResetZoom = { viewport.canResetZoom() },
                onResetZoom = {
                    viewport.resetZoom()
                    stageView.refresh(isMovedByUser = true)
                },
                isTouchButtonEnabled = deckPanel != DeckPanel.Keyboard,
                deckControls = {
                    PaletteMenu(model, isKeyboardShown = true, canFloat = false, onManage = manageKeyPalette) { open ->
                        MenuCap(onClick = open) {
                            Icon(Icons.Filled.Tune, contentDescription = stringResource(R.string.palette_key_presets), tint = MaterialTheme.colorScheme.onSurface)
                        }
                    }
                    Row(
                        modifier = Modifier.weight(1f).paletteScroll().padding(start = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) { PaletteKeys(model) }
                },
            )
            when (deckPanel) {
                DeckPanel.Keyboard -> DeckKeyboardPanel(
                    model, deckPointer,
                    trackpad = Modifier.stageGestures(
                        touchMode = { TouchMode.Trackpad },
                        layout = { currentLayout },
                        cursor = cursor,
                        pinch = NoPinch,
                        edges = edges,
                        feedback = feedback,
                        currentLongPressMillis = { currentLongPressMillis },
                        onThreeFingerSwipeUp = { model.toggleWidgets() },
                        deck = deckPointer,
                        onLongPress = { haptics.performHapticFeedback(HapticFeedbackType.LongPress) },
                        onInput = sendStageInput,
                    ),
                )
                DeckPanel.Gamepad -> Box(Modifier.fillMaxWidth().weight(1f).background(Color(0xFF1C1C1E))) {
                    VirtualGamepadOverlay(model, bottomInsetDp = 0f, hasOwnArea = true)
                }
                DeckPanel.Text -> DeckTextPanel(composingText, isKeyboardShown) { if (isKeyboardShown) hideKeyboard() else showKeyboard() }
            }
        }
    } else if (isPaletteDocked && !isInPictureInPicture) Spacer(modifier = Modifier.fillMaxWidth().height(PALETTE_BAR_DP.dp))
    }
    if (isPaletteDocked && !isInDeck && !isInPictureInPicture) {
        PaletteBar(
            model,
            keyboardDp = keyboardPx / density.density,
            isKeyboardShown = isKeyboardShown,
            showsKeys = !model.paletteIsFloating,
            onKeyboard = { if (isKeyboardShown) hideKeyboard() else showKeyboard() },
            onManage = manageKeyPalette,
        )
    }
    }
    }
    if (!isInPictureInPicture) WidgetOverlay(model)
    }
}

/** What the software keyboard, or the hardware keyboard through [RemoteTextInputView], types into the remote window. */
@Composable
internal fun rememberStageTextSink(model: ClientViewModel, onComposing: (String) -> Unit): RemoteTextInputView.Sink {
    val currentOnComposing by rememberUpdatedState(onComposing)
    return remember(model) {
        object : RemoteTextInputView.Sink {
            override fun text(text: String) {
                // Nothing reaches the remote window behind the server's widgets (A-67).
                if (model.widgetOverlayServerId != null) return
                // With a modifier of the bar on, a typed character is a shortcut (⌃ then "c").
                if (!model.paletteTyped(text)) model.sendInput(StageInput.Text(text))
            }

            override fun hardwareKey(event: android.view.KeyEvent) = model.hardwareKey(event)

            // With the bar's modifiers on it, as a hardware key has them (Control and then Backspace).
            override fun key(androidKeyCode: Int, isDown: Boolean, isRepeat: Boolean) {
                if (model.widgetOverlayServerId != null) return
                model.softKey(androidKeyCode, isDown, isRepeat)
            }

            // With the device's own input method, a character it handed back as a key is text (A-43).
            override fun typedKey(event: android.view.KeyEvent) =
                model.widgetOverlayServerId == null && model.usesLocalInputMethod && model.typeUnconsumedKey(event)

            override fun composing(text: String) {
                currentOnComposing(text)
                model.isImeComposing = text.isNotEmpty()
            }
        }
    }
}

/** Two fingers on the trackpad in the lower half scroll and never zoom the window. */
internal object NoPinch : StagePinch {
    override fun isEnabled() = false
    override fun begin(xDp: Double, yDp: Double) = Unit
    override fun update(scale: Double, xDp: Double, yDp: Double) = Unit
    override fun end() = Unit
}

/**
 * Another client works this window's server with its controls only (G-118): the server's pointer is drawn where that client has
 * it until this device points here itself; in trackpad mode this device's cursor goes there. A zoomed-in view follows it.
 */
@Composable
private fun RemotePointerOverlay(
    model: ClientViewModel,
    stageView: StageView,
    cursor: StageCursor,
    mode: TouchMode,
    layout: () -> StageLayout,
    dialogs: () -> List<DialogPlacement>,
    sprite: uniffi.dm_android.CursorSprite?,
    bitmap: androidx.compose.ui.graphics.ImageBitmap?,
) {
    // Where the pointer is in shares of the window's picture: over a dialog, from the dialog's place on the stage.
    fun place(pointer: uniffi.dm_android.RemotePointer): Pair? {
        if (pointer.windowId == model.stageWindowId) return Pair(pointer.x, pointer.y)
        val content = layout().content
        val rect = dialogs().firstOrNull { it.windowId == pointer.windowId }?.rect ?: return null
        return Pair((rect.left + pointer.x * rect.width - content.left) / content.width, (rect.top + pointer.y * rect.height - content.top) / content.height)
    }
    val pointer = model.stagePointer()
    LaunchedEffect(pointer, mode, stageView) {
        val position = pointer?.let(::place) ?: return@LaunchedEffect
        if (mode == TouchMode.Trackpad) cursor.take(position.x, position.y)
        model.notePointer(position.x, position.y)
        val held = stageView.viewport.clampedCursor(position.x, position.y)
        val current = layout()
        val dx = (position.x - held.x) * current.contentWidthDp
        val dy = (position.y - held.y) * current.contentHeightDp
        if (kotlin.math.abs(dx) > 0.5 || kotlin.math.abs(dy) > 0.5) {
            stageView.viewport.scrollForEdge(dx, dy)
            stageView.refresh(isMovedByUser = true)
        }
    }
    val position = pointer?.let(::place)
    if (position == null || mode == TouchMode.Trackpad || sprite == null || bitmap == null) return
    val current = layout()
    val pixelsPerPoint = 1f / current.remotePointsPerPixel.toFloat().coerceAtLeast(1e-6f)
    Image(
        bitmap = bitmap,
        contentDescription = null,
        modifier = Modifier
            .offset {
                IntOffset(
                    (current.content.left + position.x * current.content.width - sprite.hotX * pixelsPerPoint).roundToInt(),
                    (current.content.top + position.y * current.content.height - sprite.hotY * pixelsPerPoint).roundToInt(),
                )
            }
            .size((sprite.width * pixelsPerPoint / current.density).dp, (sprite.height * pixelsPerPoint / current.density).dp),
    )
}

/**
 * The small map of the video and the part of it that is visible, at the stage's bottom-left above the keyboard, while some
 * of the video is out of sight (zoomed in, or behind the keyboard). Dragging on it moves the visible part. It fades after
 * [MAP_SHOWN_MILLIS] without the video moving; the touches that reach it then go to the remote window.
 */
@Composable
private fun androidx.compose.foundation.layout.BoxScope.StageMap(
    stageView: StageView,
    obscuredDp: Float,
    statsCorner: StatisticsCorner,
) {
    val density = LocalDensity.current
    var isShown by remember { mutableStateOf(false) }
    val map = stageView.map
    LaunchedEffect(stageView.movedByUser, map != null) {
        if (map == null) {
            isShown = false
            return@LaunchedEffect
        }
        isShown = true
        delay(MAP_SHOWN_MILLIS)
        // Not while a finger is on it.
        while (stageView.viewport.isDraggingMap()) delay(200)
        isShown = false
    }
    if (!isShown || map == null) return
    val isLeading = statsCorner == StatisticsCorner.BOTTOM_TRAILING
    Box(
        modifier = Modifier
            .align(if (isLeading) Alignment.BottomStart else Alignment.BottomEnd)
            .offset(x = if (isLeading) 12.dp else (-12).dp, y = -(obscuredDp + 12f).dp)
            .size(map.width.dp, map.height.dp)
            .background(Color(0x99000000))
            .pointerInput(stageView) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    down.consume()
                    fun dp(offset: Offset) = Offset(offset.x / density.density, offset.y / density.density)
                    val start = dp(down.position)
                    if (!stageView.viewport.beginMapDrag(start.x.toDouble(), start.y.toDouble())) return@awaitEachGesture
                    stageView.refresh(isMovedByUser = true)
                    while (true) {
                        val event = awaitPointerEvent()
                        event.changes.forEach { it.consume() }
                        val change = event.changes.firstOrNull() ?: break
                        if (!change.pressed) break
                        val at = dp(change.position)
                        stageView.viewport.dragMapTo(at.x.toDouble(), at.y.toDouble())
                        stageView.refresh(isMovedByUser = true)
                    }
                    stageView.viewport.endMapDrag()
                    stageView.refresh(isMovedByUser = true)
                }
            },
    ) {
        Canvas(modifier = Modifier.fillMaxSize()) {
            val unit = density.density
            drawRect(Color(0x55FFFFFF), size = size)
            val visible = map.visible
            drawRect(
                Color(0xCC7799DD),
                topLeft = Offset((visible.left * unit).toFloat(), (visible.top * unit).toFloat()),
                size = Size((visible.width * unit).toFloat(), (visible.height * unit).toFloat()),
            )
            drawRect(Color.White, size = size, style = Stroke(width = 1.5f * unit))
        }
    }
}

/**
 * The scroll of a row of palette keys. The row reaches the side of the screen, where a drag is the system's Back gesture and
 * closed the stage while the keys were scrolled (A-77, 2026-12-31): the gesture is off on the row, over the margin beside it too.
 */
@Composable
internal fun Modifier.paletteScroll(): Modifier {
    val margin = with(LocalDensity.current) { 16.dp.toPx() }
    return systemGestureExclusion { Rect(-margin, 0f, it.size.width + margin, it.size.height.toFloat()) }
        .horizontalScroll(rememberScrollState())
}

/**
 * The key palette (A-11): the row of keys a software keyboard lacks — Escape, Tab, the modifiers, the arrows, shortcuts —
 * on top of the keyboard. A modifier tapped once applies to the next key; tapped twice quickly it stays down (shown as
 * locked). Keys that repeat (arrows, delete) go on while held. The first cap puts the keyboard away or brings it back (the
 * bar stays, A-52; the iPad's text field does this), the next names the preset and opens its menu. While the app's bar
 * floats ([showsKeys] false) only the keyboard cap is here.
 */
@Composable
private fun androidx.compose.foundation.layout.BoxScope.PaletteBar(
    model: ClientViewModel,
    keyboardDp: Float,
    isKeyboardShown: Boolean,
    showsKeys: Boolean,
    onKeyboard: () -> Unit,
    onManage: () -> Unit,
) {
    Row(
        modifier = Modifier
            .align(Alignment.BottomStart)
            .offset(y = -keyboardDp.dp)
            .fillMaxWidth()
            .size(width = Dp.Unspecified, height = PALETTE_BAR_DP.dp)
            // A touch on the bar's empty parts does not reach the stage: the bar is the stage's sibling drawn over it, and
            // its scroll takes the touch (siblings share no pointer input). Nothing may consume the changes out here: the
            // scroll and the caps look for a consumed change on the final pass and give up the drag or the tap (review of
            // f1bbcef..f1c51b2, 2026-12-04).
            .background(MaterialTheme.colorScheme.surface.copy(alpha = 0.94f))
            .paletteScroll()
            .padding(horizontal = 6.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        MenuCap(onClick = onKeyboard) {
            Icon(
                if (isKeyboardShown) Icons.Filled.KeyboardHide else Icons.Filled.Keyboard,
                contentDescription = stringResource(if (isKeyboardShown) R.string.palette_hide_keyboard else R.string.palette_show_keyboard),
                tint = MaterialTheme.colorScheme.onSurface,
            )
        }
        if (showsKeys) {
            PaletteMenu(model, isKeyboardShown = true, onManage = onManage) { open ->
                MenuCap(onClick = open) { Text(presetDisplayName(model.paletteName, model.paletteIsBuiltIn), color = MaterialTheme.colorScheme.onSurface, maxLines = 1) }
            }
            PaletteKeys(model)
        }
    }
}

/**
 * The text the software keyboard is composing (A-25), underlined above the keyboard and the bar like the field of iOS's input
 * bar shows it: the remote window gets it when the keyboard commits it.
 */
@Composable
private fun androidx.compose.foundation.layout.BoxScope.ComposingPill(text: String, bottomDp: Float) {
    Text(
        text = text,
        color = MaterialTheme.colorScheme.onSurface,
        maxLines = 1,
        overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
        textDecoration = androidx.compose.ui.text.style.TextDecoration.Underline,
        modifier = Modifier
            .align(Alignment.BottomCenter)
            .offset(y = -(bottomDp + 8f).dp)
            .widthIn(max = 480.dp)
            .background(MaterialTheme.colorScheme.surface.copy(alpha = 0.94f), RoundedCornerShape(50))
            .padding(horizontal = 16.dp, vertical = 6.dp),
    )
}

/** The keys of the app's preset, side by side (the docked bar and the floating one). */
@Composable
internal fun PaletteKeys(model: ClientViewModel, isEnabled: Boolean = true) {
    model.paletteCaps.forEachIndexed { index, cap ->
        val isOn = cap.modifier == ModifierCap.ONCE || cap.modifier == ModifierCap.LOCKED
        PaletteCap(
            title = cap.title,
            mouse = cap.mouse,
            color = if (isOn) MaterialTheme.brand.brand else MaterialTheme.colorScheme.surfaceVariant,
            contentColor = if (isOn) Color.White else MaterialTheme.colorScheme.onSurface,
            isLocked = cap.modifier == ModifierCap.LOCKED,
            repeats = cap.repeats,
            isEnabled = isEnabled,
            onPress = { model.pressPalette(index) },
        )
    }
}

/** A cap that opens a menu when tapped (a plain click: the keys act on the touch down, this one must not). */
@Composable
internal fun MenuCap(onClick: () -> Unit, content: @Composable () -> Unit) {
    Box(
        modifier = Modifier
            .height(40.dp)
            .widthIn(min = 44.dp)
            .background(MaterialTheme.colorScheme.surfaceVariant, RoundedCornerShape(8.dp))
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 10.dp),
        contentAlignment = Alignment.Center,
    ) { content() }
}

/**
 * The menu of the bar (`KeyPalettePresetMenu`): the presets with the app's checked (choosing one remembers it for the app),
 * whether the app's bar floats, and the editor.
 */
@Composable
internal fun PaletteMenu(model: ClientViewModel, isKeyboardShown: Boolean, onManage: () -> Unit, canFloat: Boolean = true, anchor: @Composable (open: () -> Unit) -> Unit) {
    var isOpen by remember { mutableStateOf(false) }
    Box {
        anchor { isOpen = true }
        // Not focusable: a popup that takes the focus takes it from the view that holds the soft keyboard, and the keyboard
        // (and the docked bar on it) would go away.
        DropdownMenu(expanded = isOpen, onDismissRequest = { isOpen = false }, properties = PopupProperties(focusable = false)) {
            // Read when the menu opens, so that a preset made in the editor is there.
            val presets = remember(isOpen) { model.palettePresets() }
            presets.forEach { preset ->
                DropdownMenuItem(
                    text = { Text(presetDisplayName(preset.name, preset.isBuiltIn)) },
                    leadingIcon = { if (preset.id == model.palettePresetId) Icon(Icons.Filled.Check, contentDescription = null) else Box(Modifier.size(24.dp)) },
                    onClick = {
                        isOpen = false
                        model.choosePalette(preset.id)
                    },
                )
            }
            HorizontalDivider()
            // In the lower half of the stage the bar has its own place.
            if (canFloat) DropdownMenuItem(
                text = { Text(stringResource(R.string.palette_float)) },
                leadingIcon = { if (model.paletteIsFloating) Icon(Icons.Filled.Check, contentDescription = null) else Box(Modifier.size(24.dp)) },
                onClick = {
                    isOpen = false
                    model.setPaletteFloating(!model.paletteIsFloating, isKeyboardShown)
                },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.app_controls_ellipsis)) },
                leadingIcon = { Icon(Icons.Filled.Tune, contentDescription = null) },
                onClick = {
                    isOpen = false
                    model.openAppControls()
                },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.palette_manage)) },
                leadingIcon = { Icon(Icons.AutoMirrored.Filled.ListAlt, contentDescription = null) },
                onClick = {
                    isOpen = false
                    onManage()
                },
            )
        }
    }
}

/**
 * The key palette floating over the window, for apps whose bar floats (`FloatingKeyPalette`): the same preset and
 * modifiers as the docked bar, without the software keyboard, and without moving the picture. Moved with its grip, kept
 * wholly on screen and above the keyboard ([floatingPaletteCenter]), where it was left, and folded into one round
 * button when not wanted.
 */
@Composable
private fun androidx.compose.foundation.layout.BoxScope.FloatingPalette(
    model: ClientViewModel,
    areaWidthDp: Double,
    areaHeightDp: Double,
    keyboardDp: Double,
    isPaletteDocked: Boolean,
    onManage: () -> Unit,
) {
    val density = LocalDensity.current.density
    val moveDescription = stringResource(R.string.palette_move)
    val layout = model.floatingPalette
    var sizeDp by remember { mutableStateOf(Size.Zero) }
    // The bar's position (fractions of the area) while it is dragged, and its center when the drag began.
    var dragPosition by remember { mutableStateOf<Pair?>(null) }
    var dragStart by remember { mutableStateOf<Pair?>(null) }
    var dragTotal by remember { mutableStateOf(Offset.Zero) }
    val visibleHeight = (areaHeightDp - keyboardDp).coerceAtLeast(0.0)
    fun centerOf(position: Pair) = floatingPaletteCenter(
        position, sizeDp.width.toDouble(), sizeDp.height.toDouble(), areaWidthDp, areaHeightDp, visibleHeight,
    )
    val center = centerOf(dragPosition ?: Pair(layout.x, layout.y))
    val currentCenter by rememberUpdatedState(center)
    val currentCenterOf by rememberUpdatedState(::centerOf)
    fun startDrag() {
        dragStart = currentCenter
        dragTotal = Offset.Zero
    }
    fun dragBy(amount: Offset) {
        dragTotal += amount
        val start = dragStart ?: currentCenter
        val moved = Pair(start.x + dragTotal.x / density, start.y + dragTotal.y / density)
        val kept = currentCenterOf(floatingPalettePosition(moved, areaWidthDp, areaHeightDp))
        dragPosition = floatingPalettePosition(kept, areaWidthDp, areaHeightDp)
    }
    fun endDrag() {
        dragPosition?.let { model.setFloatingPosition(it.x, it.y) }
        dragPosition = null
        dragStart = null
    }
    val moveBar = Modifier.dragOrTap(areaWidthDp, areaHeightDp, onTap = null, onDragStart = ::startDrag, onDrag = ::dragBy, onDragEnd = ::endDrag)
    val unfold = Modifier.dragOrTap(areaWidthDp, areaHeightDp, onTap = { model.setFloatingCollapsed(false) }, onDragStart = ::startDrag, onDrag = ::dragBy, onDragEnd = ::endDrag)
    Box(
        modifier = Modifier
            .align(Alignment.TopStart)
            .offset { IntOffset(((center.x - sizeDp.width / 2) * density).roundToInt(), ((center.y - sizeDp.height / 2) * density).roundToInt()) }
            .onSizeChanged { sizeDp = Size(it.width / density, it.height / density) }
            // Until it has been measured it would flash at the wrong place.
            .alpha(if (sizeDp.width > 0f) 1f else 0f),
    ) {
        if (layout.isCollapsed) {
            val isModifierOn = model.paletteCaps.any { it.modifier == ModifierCap.ONCE || it.modifier == ModifierCap.LOCKED }
            Box(
                modifier = Modifier
                    .size(48.dp)
                    .background(if (isModifierOn) MaterialTheme.brand.brand else MaterialTheme.colorScheme.surface.copy(alpha = 0.94f), CircleShape)
                    .then(unfold),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Filled.Keyboard, contentDescription = stringResource(R.string.palette_show), tint = if (isModifierOn) Color.White else MaterialTheme.colorScheme.onSurface)
            }
        } else {
            Row(
                modifier = Modifier
                    .widthIn(max = (areaWidthDp - 2 * 8).coerceAtLeast(0.0).dp)
                    .background(MaterialTheme.colorScheme.surface.copy(alpha = 0.96f), RoundedCornerShape(14.dp))
                    .padding(6.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                // The grip: a capsule upright, as a sheet's grabber turned.
                Box(
                    modifier = Modifier
                        .size(width = 22.dp, height = 36.dp)
                        .then(moveBar)
                        .semantics { contentDescription = moveDescription },
                    contentAlignment = Alignment.Center,
                ) {
                    Box(Modifier.size(width = 5.dp, height = 22.dp).background(MaterialTheme.colorScheme.outline, CircleShape))
                }
                PaletteMenu(model, isKeyboardShown = isPaletteDocked, onManage = onManage) { open ->
                    MenuCap(onClick = open) {
                        Icon(Icons.Filled.Tune, contentDescription = stringResource(R.string.palette_key_presets), tint = MaterialTheme.colorScheme.onSurface)
                    }
                }
                // The keys at their own width while they fit, else a row that scrolls.
                Row(
                    modifier = Modifier.weight(1f, fill = false).paletteScroll(),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) { PaletteKeys(model) }
                Box(
                    modifier = Modifier
                        .size(width = 32.dp, height = 36.dp)
                        .clickable(role = Role.Button) { model.setFloatingCollapsed(true) },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.Filled.KeyboardArrowDown, contentDescription = stringResource(R.string.palette_fold), tint = MaterialTheme.colorScheme.onSurface)
                }
            }
        }
    }
}

/**
 * A touch that moves a floating bar, or taps it ([onTap], when given). The touch is consumed from its first moment: a
 * touch the stage's gestures also saw would move the remote cursor or click the window under the bar.
 */
private fun Modifier.dragOrTap(
    key1: Any?,
    key2: Any?,
    onTap: (() -> Unit)?,
    onDragStart: () -> Unit,
    onDrag: (Offset) -> Unit,
    onDragEnd: () -> Unit,
): Modifier = pointerInput(key1, key2) {
    awaitEachGesture {
        val down = awaitFirstDown()
        down.consume()
        var total = Offset.Zero
        var isDragging = false
        while (true) {
            val event = awaitPointerEvent()
            val change = event.changes.firstOrNull { it.id == down.id } ?: break
            // Before the touch is consumed: how far it moved since the last event.
            val delta = change.position - change.previousPosition
            change.consume()
            if (!change.pressed) {
                if (isDragging) onDragEnd() else onTap?.invoke()
                return@awaitEachGesture
            }
            total += delta
            if (!isDragging && total.getDistance() > viewConfiguration.touchSlop) {
                isDragging = true
                onDragStart()
                onDrag(total)
            } else if (isDragging) {
                onDrag(delta)
            }
        }
        if (isDragging) onDragEnd()
    }
}

/** Whether the finger of [down] lifts where it went down: false once it moves past the touch slop or its touch is taken. */
private suspend fun AwaitPointerEventScope.awaitTap(down: PointerInputChange): Boolean {
    var moved = Offset.Zero
    while (true) {
        val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: return false
        if (change.isConsumed) return false
        moved += change.position - change.previousPosition
        if (moved.getDistance() > viewConfiguration.touchSlop) return false
        if (!change.pressed) {
            change.consume()
            return true
        }
    }
}

@Composable
private fun PaletteCap(
    title: String,
    mouse: MouseCap? = null,
    color: Color,
    contentColor: Color,
    isLocked: Boolean = false,
    repeats: Boolean = false,
    isEnabled: Boolean = true,
    onPress: () -> Unit,
) {
    val currentPress by rememberUpdatedState(onPress)
    Box(
        modifier = Modifier
            .height(40.dp)
            .widthIn(min = 44.dp)
            .alpha(if (isEnabled) 1f else 0.38f)
            .background(color, androidx.compose.foundation.shape.RoundedCornerShape(8.dp))
            .pointerInput(repeats, isEnabled) {
                if (!isEnabled) return@pointerInput
                awaitEachGesture {
                    val down = awaitFirstDown()
                    // Pressed when the finger lifts, so that a finger that starts a swipe along the row (past the touch slop)
                    // scrolls it instead of pressing the key it began on. A key that repeats starts to once it is held still
                    // (the iPad's `buttonRepeatBehavior`); until then the row can take the swipe from it too.
                    val isTap = if (repeats) withTimeoutOrNull(REPEAT_DELAY_MILLIS) { awaitTap(down) } else awaitTap(down)
                    if (isTap == false) return@awaitEachGesture
                    currentPress()
                    if (isTap == true) return@awaitEachGesture
                    // The time of the next press: a finger that trembles, or another one on the screen, does not put it off.
                    var nextAt = SystemClock.uptimeMillis() + REPEAT_INTERVAL_MILLIS
                    while (true) {
                        val left = nextAt - SystemClock.uptimeMillis()
                        val event = if (left > 0) withTimeoutOrNull(left) { awaitPointerEvent() } else null
                        if (event == null) {
                            // Still held: the key repeats.
                            currentPress()
                            nextAt = SystemClock.uptimeMillis() + REPEAT_INTERVAL_MILLIS
                            continue
                        }
                        event.changes.forEach { it.consume() }
                        if (event.changes.none { it.pressed }) break
                    }
                }
            }
            .padding(horizontal = 10.dp),
        contentAlignment = Alignment.Center,
    ) {
        if (mouse != null) {
            Icon(
                imageVector = mouse.icon(),
                contentDescription = stringResource(mouse.descriptionRes()),
                tint = contentColor,
                modifier = Modifier.size(20.dp),
            )
        } else {
            Text(title, color = contentColor, maxLines = 1)
        }
        // A modifier that stays down is marked by a white capsule under the key's name (the iPad's mark), not by a symbol.
        if (isLocked) {
            Box(
                Modifier
                    .align(Alignment.BottomCenter)
                    .padding(bottom = 3.dp)
                    .size(width = 14.dp, height = 3.dp)
                    .background(Color.White, CircleShape),
            )
        }
    }
}

private fun MouseCap.icon() = when (this) {
    MouseCap.CLICK -> Icons.Filled.AdsClick
    MouseCap.RIGHT_CLICK -> Icons.AutoMirrored.Filled.MenuOpen
    MouseCap.MIDDLE_CLICK -> Icons.Filled.Mouse
    MouseCap.SCROLL_UP -> Icons.Filled.ArrowCircleUp
    MouseCap.SCROLL_DOWN -> Icons.Filled.ArrowCircleDown
    MouseCap.SCROLL_LEFT -> Icons.Filled.ArrowCircleLeft
    MouseCap.SCROLL_RIGHT -> Icons.Filled.ArrowCircleRight
}

private fun MouseCap.descriptionRes() = when (this) {
    MouseCap.CLICK -> R.string.mouse_click
    MouseCap.RIGHT_CLICK -> R.string.mouse_right_click
    MouseCap.MIDDLE_CLICK -> R.string.mouse_middle_click
    MouseCap.SCROLL_UP -> R.string.mouse_scroll_up
    MouseCap.SCROLL_DOWN -> R.string.mouse_scroll_down
    MouseCap.SCROLL_LEFT -> R.string.mouse_scroll_left
    MouseCap.SCROLL_RIGHT -> R.string.mouse_scroll_right
}
