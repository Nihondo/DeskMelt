package com.dmng.deskmelt.android

import android.os.SystemClock
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardHide
import androidx.compose.material.icons.filled.Mouse
import androidx.compose.material.icons.filled.SportsEsports
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.PathBuilder
import androidx.compose.ui.graphics.vector.path
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.dm_android.ClickCounter
import uniffi.dm_android.KeyLayout
import uniffi.dm_android.ScreenKeyboardLayout
import uniffi.dm_android.ScreenKeyboardStyle
import uniffi.dm_android.ScreenWheelDrag
import uniffi.dm_android.ServerKind
import uniffi.dm_android.StageButton
import uniffi.dm_android.StageInput
import uniffi.dm_android.screenWheelInput
import uniffi.dm_android.screenKeyboardRowCount
import uniffi.dm_android.screenKeyboardUnitsWide
import uniffi.dm_android.screenWheelNotchLength
import uniffi.dm_android.stageSplitDefaultShare
import uniffi.dm_android.stageSplitShare

/** The stage's own line icons, drawn like the Material ones around them. */
private fun ImageVector.Builder.line(width: Float, draw: PathBuilder.() -> Unit) = path(
    stroke = SolidColor(Color.Black), strokeLineWidth = width, strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round,
    pathBuilder = draw,
)

private fun ImageVector.Builder.box(left: Float, top: Float, right: Float, bottom: Float, radius: Float, width: Float) = line(width) {
    moveTo(left + radius, top)
    lineTo(right - radius, top)
    quadTo(right, top, right, top + radius)
    lineTo(right, bottom - radius)
    quadTo(right, bottom, right - radius, bottom)
    lineTo(left + radius, bottom)
    quadTo(left, bottom, left, bottom - radius)
    lineTo(left, top + radius)
    quadTo(left, top, left + radius, top)
    close()
}

/** The picture of the drawn keyboard: keys with a trackpad under them (the iPad's `KeyboardTrackpadShape`). */
private val KeyboardTrackpadIcon: ImageVector = ImageVector.Builder(
    name = "KeyboardTrackpad", defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f,
).apply {
    box(3f, 3f, 21f, 21f, 3f, width = 1.6f)
    // The keys: dots, as a very short line with round ends.
    for (x in listOf(7f, 10.33f, 13.67f, 17f)) line(1.6f) { moveTo(x, 7f); lineTo(x + 0.01f, 7f) }
    line(1.6f) { moveTo(7f, 11f); lineTo(17f, 11f) }
    box(8f, 14f, 16f, 18f, 1f, width = 1.6f)
}.build()

/** The two halves: a screen with a line across, as the iPad's. Material's filled one is too close to the menu button's bars. */
val TwoHalvesIcon: ImageVector = ImageVector.Builder(
    name = "TwoHalves", defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f,
).apply {
    box(3f, 4f, 21f, 20f, 2f, width = 2f)
    line(2f) { moveTo(3f, 12f); lineTo(21f, 12f) }
}.build()

/** What is in the lower half of the stage while it is in two halves (A-75, the iPad's `DeckPanel`). */
enum class DeckPanel(val title: Int, val icon: ImageVector) {
    /** Keys and a trackpad, as on a laptop. */
    Keyboard(R.string.keyboard_and_trackpad, KeyboardTrackpadIcon),

    /** The on-screen game pad, as on a handheld console. */
    Gamepad(R.string.on_screen_game_pad, Icons.Filled.SportsEsports),

    /** This device's own keyboard: the picture of a keyboard is this one, here and in the toolbar. */
    Text(R.string.type_with_device_keyboard, Icons.Filled.Keyboard),
}

/** The room, in dp, of the lower half's buttons and its text row: what the software keyboard must leave in sight. */
const val DECK_TEXT_PANEL_DP = 112f

/**
 * The mouse buttons beside the trackpad: one is down for as long as a finger is on it, at the trackpad's cursor (the iPad's
 * `RemotePointerInput.pressPadButton`). The trackpad's gestures ([stageGestures]) read it: with a button held, a finger that
 * moves drags with that button and neither a tap nor a long press clicks.
 */
class DeckPointer(private val cursor: StageCursor) {
    /** The button held here. */
    var button: StageButton? = null
        private set

    /** When a button went down last (uptime): the touch that was down then only moves the cursor from there on. */
    var pressedAt = Long.MIN_VALUE / 2
        private set

    /** The trackpad's own drag holds the left button: the buttons here wait. */
    var isGestureHolding = false

    /** The modifiers of the keyboard above the trackpad (`KeyEvent.META_*`), and where the input goes. */
    var metaState: () -> Int = { 0 }
    var layout: () -> StageLayout? = { null }
    var send: (StageInput) -> Unit = {}
    private val clicks = ClickCounter()
    private var clickCount = 1L

    fun press(pressed: StageButton) {
        val stage = layout() ?: return
        if (button != null || isGestureHolding) return
        button = pressed
        pressedAt = SystemClock.uptimeMillis()
        clickCount = if (pressed == StageButton.LEFT) clicks.click(cursor.x * stage.contentWidthDp, cursor.y * stage.contentHeightDp, pressedAt) else 1L
        send(StageInput.MouseMove(cursor.x, cursor.y, metaState()))
        send(StageInput.MouseDown(pressed, cursor.x, cursor.y, clickCount, metaState()))
    }

    fun release(released: StageButton) {
        if (button != released) return
        button = null
        send(StageInput.MouseUp(released, cursor.x, cursor.y, clickCount, metaState()))
    }

    /** The wheel turned by whole notches (positive is up). */
    fun turnWheel(notches: Int) {
        if (notches != 0) send(screenWheelInput(cursor.x, cursor.y, notches, metaState()))
    }
}

/** The grip between the halves: dragged it changes their share, tapped twice it makes them equal again. Sizes are dp. */
@Composable
fun DeckGrip(share: Double, stageHeightDp: Double, gripHeightDp: Double, modifier: Modifier, onDrag: (Double) -> Unit, onEnd: (Double) -> Unit) {
    val label = stringResource(R.string.divider_between_halves)
    val currentShare by rememberUpdatedState(share)
    val currentHeight by rememberUpdatedState(stageHeightDp)
    val drag by rememberUpdatedState(onDrag)
    val end by rememberUpdatedState(onEnd)
    Box(
        modifier = modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.background)
            .pointerInput(Unit) { detectTapGestures(onDoubleTap = { end(stageSplitDefaultShare()) }) }
            .pointerInput(Unit) {
                // Where the grip's middle is: it moves with the finger, so the distances between two events add up.
                var middle = 0.0
                detectVerticalDragGestures(
                    onDragStart = { middle = (currentHeight - gripHeightDp) * currentShare + gripHeightDp / 2 },
                    onDragEnd = { end(stageSplitShare(middle, currentHeight)) },
                    onDragCancel = { end(stageSplitShare(middle, currentHeight)) },
                ) { change, amount ->
                    change.consume()
                    middle += amount / density
                    drag(stageSplitShare(middle, currentHeight))
                }
            }
            .semantics {
                contentDescription = label
                progressBarRangeInfo = ProgressBarRangeInfo(share.toFloat(), 0f..1f)
                setProgress { value ->
                    end(value.toDouble())
                    true
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.size(width = 56.dp, height = 5.dp).background(MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.5f), CircleShape))
    }
}

/**
 * The panels, side by side. The drawn keyboard's button chooses the kind of keyboard while that is shown (the iPad's
 * `DeckPanelPicker`). The lower half leaves this device's keyboard to its button among the stage's. [hasKeyboard] false: on a narrow screen the first panel is only the trackpad.
 */
@Composable
fun DeckPanelPicker(
    model: ClientViewModel,
    shown: DeckPanel,
    panels: List<DeckPanel> = DeckPanel.entries,
    hasKeyboard: Boolean = true,
    onChoose: (DeckPanel) -> Unit,
) {
    var isKindOpen by remember { mutableStateOf(false) }
    Row(modifier = Modifier.background(MaterialTheme.colorScheme.surfaceVariant, BrandShapes.Medium)) {
        panels.forEach { panel ->
            val isShown = panel == shown
            val isTrackpad = panel == DeckPanel.Keyboard && !hasKeyboard
            val hasMenu = panel == DeckPanel.Keyboard && isShown && hasKeyboard
            val title = stringResource(if (isTrackpad) R.string.touch_trackpad else panel.title)
            Box {
                Row(
                    modifier = Modifier
                        .size(width = if (hasMenu) 56.dp else 48.dp, height = 40.dp)
                        .background(if (isShown) MaterialTheme.brand.brand else Color.Transparent, BrandShapes.Medium)
                        .clickable(role = Role.Button) { if (hasMenu) isKindOpen = true else if (!isShown) onChoose(panel) }
                        .semantics {
                            contentDescription = title
                            selected = isShown
                        },
                    horizontalArrangement = Arrangement.Center,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val tint = if (isShown) Color.White else MaterialTheme.brand.brand
                    Icon(if (isTrackpad) Icons.Filled.Mouse else panel.icon, contentDescription = null, tint = tint, modifier = Modifier.size(22.dp))
                    if (hasMenu) Icon(Icons.Filled.KeyboardArrowDown, contentDescription = null, tint = tint, modifier = Modifier.size(14.dp))
                }
                if (hasMenu) ScreenKeyboardMenu(model, isKindOpen) { isKindOpen = false }
            }
        }
    }
}

/** The layouts of the on-screen keyboard with their names, and whose keys it has: product names, the same in every language. */
@Composable
fun screenKeyboardLayouts(): List<Pair<KeyLayout, String>> =
    listOf(KeyLayout.AUTOMATIC, KeyLayout.JIS, KeyLayout.ANSI, KeyLayout.ISO).map { it to stringResource(layoutNameResource(it)) }

val SCREEN_KEYBOARD_STYLES = listOf(ScreenKeyboardStyle.MAC to "Mac", ScreenKeyboardStyle.WINDOWS to "Windows")

@Composable
private fun ScreenKeyboardMenu(model: ClientViewModel, isOpen: Boolean, onDismiss: () -> Unit) {
    val settings = model.settings ?: return
    DropdownMenu(expanded = isOpen, onDismissRequest = onDismiss) {
        @Composable
        fun choice(name: String, isChosen: Boolean, choose: () -> Unit) = DropdownMenuItem(
            text = { Text(name) },
            leadingIcon = { if (isChosen) Icon(Icons.Filled.Check, contentDescription = null) else Box(Modifier.size(24.dp)) },
            onClick = {
                onDismiss()
                choose()
            },
        )
        screenKeyboardLayouts().forEach { (layout, name) ->
            choice(name, settings.screenKeyboardLayout == layout) { model.updateSettings { it.copy(screenKeyboardLayout = layout) } }
        }
        HorizontalDivider()
        SCREEN_KEYBOARD_STYLES.forEach { (style, name) ->
            choice(name, settings.screenKeyboardStyle == style) { model.updateSettings { it.copy(screenKeyboardStyle = style) } }
        }
    }
}

/** The keyboard with the trackpad under it, and the mouse buttons and the wheel beside that (the iPad's `DeckKeyboardPanel`). */
@Composable
fun DeckKeyboardPanel(model: ClientViewModel, pointer: DeckPointer, trackpad: Modifier) {
    val isJapanese = LocalConfiguration.current.locales[0]?.language == "ja"
    // What the kind is found from: the settings, and the attached keyboards.
    val kind = remember(model.settings, model.attachedKeyboards, isJapanese) { model.screenKeyboardKind(isJapanese) }
    val style = model.settings?.screenKeyboardStyle ?: ScreenKeyboardStyle.MAC
    val isWindowsServer = model.snapshot?.platform == ServerKind.WINDOWS
    val layout = remember(kind, style, isWindowsServer) { ScreenKeyboardLayout(kind, style, isWindowsServer) }
    BoxWithConstraints(modifier = Modifier.fillMaxSize().padding(start = 4.dp, end = 4.dp, bottom = 8.dp)) {
        // Square keys while they leave the trackpad about two fifths of the height.
        val keyboardHeight = minOf(maxWidth / screenKeyboardUnitsWide().toFloat() * screenKeyboardRowCount().toFloat(), maxHeight * 0.6f)
        val width = maxWidth
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            ScreenKeyboard(model, layout, Modifier.fillMaxWidth().height(keyboardHeight))
            // The buttons under the thumbs, so that one hand holds one down while the other moves the cursor.
            Row(modifier = Modifier.fillMaxWidth().weight(1f), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                DeckMouseButton(pointer, StageButton.LEFT, stringResource(R.string.left_mouse_button), Modifier.width(width * 0.14f))
                DeckTrackpad(trackpad, Modifier.weight(1f))
                DeckWheel(pointer, Modifier.width(maxOf(width * 0.08f, 44.dp)))
                DeckMouseButton(pointer, StageButton.RIGHT, stringResource(R.string.right_mouse_button), Modifier.width(width * 0.14f))
            }
        }
    }
}

/** A trackpad with the mouse's buttons and wheel, without a keyboard (the iPad's `DeckTrackpadPanel`). */
@Composable
fun DeckTrackpadPanel(pointer: DeckPointer, trackpad: Modifier, modifier: Modifier = Modifier) {
    Column(modifier.padding(start = 8.dp, end = 8.dp, bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(modifier = Modifier.fillMaxWidth().weight(1f), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            DeckTrackpad(trackpad, Modifier.weight(1f))
            DeckWheel(pointer, Modifier.width(48.dp))
        }
        Row(modifier = Modifier.fillMaxWidth().height(64.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            DeckMouseButton(pointer, StageButton.LEFT, stringResource(R.string.left_mouse_button), Modifier.weight(1f))
            DeckMouseButton(pointer, StageButton.RIGHT, stringResource(R.string.right_mouse_button), Modifier.weight(1f))
        }
    }
}

@Composable
private fun DeckTrackpad(trackpad: Modifier, modifier: Modifier) {
    val name = stringResource(R.string.touch_trackpad)
    Box(
        modifier
            .fillMaxHeight()
            .background(deckControlColor(isPressed = false).copy(alpha = 0.6f), RoundedCornerShape(14.dp))
            .semantics { contentDescription = name }
            .then(trackpad),
    )
}

@Composable
private fun deckControlColor(isPressed: Boolean): Color {
    val isDark = MaterialTheme.colorScheme.background == Color.Black
    return if (isPressed) (if (isDark) Color(0xFF636366) else Color(0xFFAEAEB2)) else (if (isDark) Color(0xFF3A3A3C) else Color(0xFFD1D1D6))
}

@Composable
private fun DeckMouseButton(pointer: DeckPointer, button: StageButton, name: String, modifier: Modifier) {
    val haptics = LocalHapticFeedback.current
    var isPressed by remember { mutableStateOf(false) }
    // The control goes while a finger is on it: the button is let go.
    DisposableEffect(pointer) { onDispose { pointer.release(button) } }
    Box(
        modifier
            .fillMaxHeight()
            .background(deckControlColor(isPressed), RoundedCornerShape(14.dp))
            .semantics {
                contentDescription = name
                role = Role.Button
                onClick {
                    pointer.press(button)
                    pointer.release(button)
                    true
                }
            }
            .pointerInput(pointer) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    down.consume()
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    isPressed = true
                    pointer.press(button)
                    try {
                        while (true) {
                            val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                            change.consume()
                            if (!change.pressed) break
                        }
                    } finally {
                        isPressed = false
                        pointer.release(button)
                    }
                }
            },
    )
}

/**
 * The wheel turns with the finger, a notch at a time, as a mouse's does: down is toward the user and scrolls down. A tap on it
 * clicks the middle button.
 */
@Composable
private fun DeckWheel(pointer: DeckPointer, modifier: Modifier) {
    val haptics = LocalHapticFeedback.current
    val name = stringResource(R.string.mouse_wheel)
    var isPressed by remember { mutableStateOf(false) }
    // How far the ridges are shifted (px).
    var ridges by remember { mutableFloatStateOf(0f) }
    val ridgeColor = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.35f)
    val fill = deckControlColor(isPressed)
    fun click() {
        pointer.press(StageButton.MIDDLE)
        pointer.release(StageButton.MIDDLE)
    }
    Canvas(
        modifier
            .fillMaxHeight()
            .background(fill, RoundedCornerShape(14.dp))
            .clipToBounds()
            .semantics {
                contentDescription = name
                role = Role.Button
                onClick {
                    click()
                    true
                }
            }
            .pointerInput(pointer) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    down.consume()
                    isPressed = true
                    val wheel = ScreenWheelDrag((down.position.y / density).toDouble())
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            ridges += change.position.y - change.previousPosition.y
                            change.consume()
                            if (!change.pressed) {
                                // Not when the system took the touch (no MotionEvent).
                                if (event.motionEvent != null && wheel.isTap()) {
                                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                    click()
                                }
                                break
                            }
                            val notches = wheel.movedTo((change.position.y / density).toDouble())
                            if (notches != 0) {
                                haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                pointer.turnWheel(notches)
                            }
                        }
                    } finally {
                        isPressed = false
                    }
                }
            },
    ) {
        val spacing = screenWheelNotchLength().dp.toPx()
        var y = ridges.rem(spacing) - spacing
        while (y < size.height) {
            drawRoundRect(ridgeColor, Offset(size.width * 0.25f, y), Size(size.width * 0.5f, 3.dp.toPx()), CornerRadius(1.5.dp.toPx()))
            y += spacing
        }
    }
}

/**
 * The lower half while this device's keyboard types: what its input method is composing (the remote window gets it when it is
 * committed), and the button that puts the keyboard away or brings it back. A touch on the text brings it back too.
 */
@Composable
fun DeckTextPanel(composingText: String, isKeyboardShown: Boolean, onKeyboard: () -> Unit) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .weight(1f)
                .height(40.dp)
                .background(MaterialTheme.colorScheme.surfaceVariant, CircleShape)
                .clickable { if (!isKeyboardShown) onKeyboard() }
                .padding(horizontal = 16.dp),
            contentAlignment = Alignment.CenterStart,
        ) {
            val isComposing = composingText.isNotEmpty()
            Text(
                if (isComposing) composingText else stringResource(R.string.type_here_to_send),
                color = if (isComposing) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                textDecoration = if (isComposing) androidx.compose.ui.text.style.TextDecoration.Underline else null,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Box(
            modifier = Modifier.size(width = 48.dp, height = 40.dp).background(MaterialTheme.colorScheme.surfaceVariant, BrandShapes.Medium)
                .clickable(role = Role.Button, onClick = onKeyboard),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                if (isKeyboardShown) Icons.Filled.KeyboardHide else Icons.Filled.Keyboard,
                contentDescription = stringResource(if (isKeyboardShown) R.string.palette_hide_keyboard else R.string.palette_show_keyboard),
                tint = MaterialTheme.colorScheme.onSurface,
            )
        }
    }
}
