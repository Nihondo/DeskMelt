package com.dmng.deskmelt.android

import androidx.compose.foundation.background
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.FitScreen
import androidx.compose.material.icons.filled.Image
import androidx.compose.material.icons.filled.UploadFile
import androidx.compose.material.icons.filled.IndeterminateCheckBox
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.PictureInPictureAlt
import androidx.compose.material.icons.filled.SettingsRemote
import androidx.compose.material.icons.filled.SportsEsports
import androidx.compose.material.icons.filled.Widgets
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import uniffi.dm_android.StageMenuChoice
import uniffi.dm_android.StageMenuContext
import uniffi.dm_android.stageMenuRows
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.KeyboardCommandKey
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.Monitor
import androidx.compose.material.icons.filled.Mouse
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.TouchApp
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material.icons.automirrored.filled.HelpOutline
import androidx.compose.material.icons.automirrored.filled.ListAlt
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import uniffi.dm_android.KeyLayout
import uniffi.dm_android.MenuEntry
import uniffi.dm_android.MenuStep
import uniffi.dm_android.OverlaySeverity
import uniffi.dm_android.Snapshot
import uniffi.dm_android.ScreenKeyboardStyle
import uniffi.dm_android.StageInputButton
import uniffi.dm_android.StageInputState
import uniffi.dm_android.StatisticsCorner
import uniffi.dm_android.WindowSummary
import uniffi.dm_android.stageInputButtons

/** The room, in dp, a row of the bar needs for [count] buttons, and for the window's title beside them (the iPad's `barRow`). */
private fun buttonsBarMinimumDp(count: Int, spacing: Int = 2) = count * 44 + (count - 1) * spacing + 8
private const val TITLE_MINIMUM_DP = 2 + 100

/** A button of the bar: as wide as the iPad's, so that they stand as close, and as high as Android's targets. */
private val StageButtonSize = DpSize(44.dp, 48.dp)

/**
 * The bar above the stage, as the iPad's (`StageView`): Servers, the window switcher, the remote app's menus, paste, the
 * three inputs ([StageInputButtons]), the touch mode and the window's options from the left, and the window's title at
 * the right end (A-78), with what hides the bar and the × that ends the viewing (A-80). Without the room for a title there are
 * only the buttons, and with still less the buttons of the input go to a second row. The menus button is always there (dimmed when the app has no menu), so that the
 * bar does not change with the app.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun StageToolbar(
    model: ClientViewModel,
    windowId: UInt,
    input: StageInputState,
    onInput: (StageInputButton) -> Unit,
    onHide: () -> Unit,
    canResetZoom: () -> Boolean,
    onResetZoom: () -> Unit,
    /** The key palette's "Manage Presets…" (also in the window options' Key Palette submenu, G-95). */
    onManagePresets: () -> Unit,
    /** In the lower half of the stage: the key palette, behind the same buttons as over the whole window (A-77). */
    deckControls: (@Composable RowScope.() -> Unit)? = null,
    /** The trackpad in the lower half has its own way to point. */
    isTouchButtonEnabled: Boolean = true,
) {
    val snapshot = model.snapshot
    val isInDeck = deckControls != null
    var isSwitcherOpen by remember { mutableStateOf(false) }
    var isMenuOpen by remember { mutableStateOf(false) }
    var isOptionsOpen by remember { mutableStateOf(false) }
    var isTouchMenuOpen by remember { mutableStateOf(false) }
    val current = snapshot?.windows?.onStage(windowId)

    @Composable
    fun ServersButton() {
        IconButton(onClick = { model.leaveStage() }, modifier = Modifier.size(StageButtonSize)) {
            Icon(ServersIcon, contentDescription = stringResource(R.string.stage_servers))
        }
    }

    val subtitle = listOfNotNull(current?.appName, snapshot?.serverName?.ifEmpty { null }).joinToString(" — ")
    val title = current?.title?.ifBlank { null } ?: current?.appName.orEmpty()

    // The window being shown, at the right end of the bar: its title over "app — server". It opens the window switcher too.
    @Composable
    fun WindowTitle(modifier: Modifier) = Column(
        modifier = modifier
            .heightIn(min = 48.dp)
            .clip(BrandShapes.Medium)
            .clickable { isSwitcherOpen = true }
            // The window switcher says it.
            .clearAndSetSemantics {}
            .padding(horizontal = 8.dp),
        horizontalAlignment = Alignment.End,
        verticalArrangement = Arrangement.Center,
    ) {
        Text(
            title,
            style = MaterialTheme.typography.titleSmall,
            fontWeight = FontWeight.SemiBold,
            color = MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Text(
            subtitle,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }

    // The list of the server's windows.
    @Composable
    fun Switcher() = Box(
        modifier = Modifier
            .size(StageButtonSize)
            .clip(BrandShapes.Medium)
            .clickable(role = Role.Button) { isSwitcherOpen = true }
            .semantics { contentDescription = "$title — $subtitle" },
        contentAlignment = Alignment.Center,
    ) { Icon(WindowsIcon, contentDescription = stringResource(R.string.windows_title)) }

    @Composable
    fun InputButtons(buttons: List<StageInputButton>) {
        val hasMenu = model.hasMenu()
        IconButton(onClick = { isMenuOpen = true; model.requestMenuBar() }, enabled = hasMenu, modifier = Modifier.size(StageButtonSize)) {
            Icon(Icons.Filled.Menu, contentDescription = stringResource(R.string.menus_title))
        }
        // Pastes this device's clipboard into the remote window (the iPad's paste button); the room is kept when the setting is
        // off, so that the bar does not change with it.
        if (model.settings?.sharesClipboard == true) {
            IconButton(onClick = { model.pasteClipboard() }, modifier = Modifier.size(StageButtonSize)) {
                Icon(Icons.Filled.ContentPaste, contentDescription = stringResource(R.string.stage_paste))
            }
        }
        StageInputButtons(input, buttons, onPress = onInput)
        // A tap switches between pointing with the finger and the cursor; a long press opens the menu, which also offers the
        // app's default (the iPad's `touchButton`).
        val touchName = stringResource(if (model.touchMode == TouchMode.Trackpad) R.string.touch_trackpad else R.string.touch_touch)
        val touchLabel = stringResource(R.string.touch_button) + ": " + touchName
        Box {
            Box(
                modifier = Modifier
                    .size(StageButtonSize)
                    .clip(CircleShape)
                    .combinedClickable(
                        enabled = isTouchButtonEnabled,
                        role = Role.Button,
                        onClickLabel = touchLabel,
                        onClick = { model.chooseAppTouchMode(model.touchMode.toggled()) },
                        onLongClick = { isTouchMenuOpen = true },
                    )
                    .semantics { contentDescription = touchLabel },
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    if (model.touchMode == TouchMode.Trackpad) Icons.Filled.Mouse else Icons.Filled.TouchApp,
                    contentDescription = null,
                    tint = LocalContentColor.current.copy(alpha = if (isTouchButtonEnabled) 1f else 0.38f),
                )
            }
            DropdownMenu(expanded = isTouchMenuOpen, onDismissRequest = { isTouchMenuOpen = false }) {
                current?.appName?.takeIf { it.isNotEmpty() }?.let { app ->
                    Text(
                        app,
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                    )
                }
                TouchMenuItems(model) { isTouchMenuOpen = false }
            }
        }
    }

    @Composable
    fun OptionsButton() {
        Box {
            IconButton(onClick = { isOptionsOpen = true }, modifier = Modifier.size(StageButtonSize)) {
                Icon(Icons.Filled.MoreVert, contentDescription = stringResource(R.string.window_options))
            }
            StageOptionsMenu(
                model = model,
                windowId = windowId,
                window = current,
                isOpen = isOptionsOpen,
                onDismiss = { isOptionsOpen = false },
                onHide = onHide,
                canResetZoom = canResetZoom(),
                onResetZoom = onResetZoom,
                onManagePresets = onManagePresets,
                onInput = onInput,
                isInDeck = isInDeck,
            )
        }
    }

    // Only where the title keeps its width; the options' menu has the row everywhere.
    @Composable
    fun HideButton() = IconButton(onClick = onHide, modifier = Modifier.size(StageButtonSize)) {
        Icon(Icons.Filled.KeyboardArrowUp, contentDescription = stringResource(R.string.hide_toolbar), tint = MaterialTheme.colorScheme.onSurface)
    }

    // Ends the viewing only, whatever the setting "Close Button" says: the window stays open on the remote machine.
    @Composable
    fun StopButton() {
        val label = stringResource(R.string.stop_viewing)
        IconButton(onClick = { model.stopViewingFromBar(windowId) }, modifier = Modifier.size(StageButtonSize).semantics { stateDescription = title }) {
            Icon(Icons.Filled.Close, contentDescription = label, tint = MaterialTheme.colorScheme.onSurface)
        }
    }

    // The buttons are the same, in the same order and at the same place, in one piece and in the lower half; behind them are the
    // window's title, or the key palette.
    @Composable
    fun ButtonsRow(buttons: List<StageInputButton>, spacing: Int = 2, rest: @Composable RowScope.() -> Unit) = Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(spacing.dp),
    ) {
        ServersButton()
        Switcher()
        InputButtons(buttons)
        OptionsButton()
        rest()
        StopButton()
    }

    if (deckControls != null) {
        BrandContent { ButtonsRow(stageInputButtons(true, 0.0), rest = deckControls) }
    } else Surface(color = MaterialTheme.colorScheme.surface, contentColor = MaterialTheme.brand.brand, shadowElevation = 2.dp) {
        BoxWithConstraints(modifier = Modifier.fillMaxWidth()) {
            val buttons = stageInputButtons(model.canSplitStage, maxWidth.value.toDouble())
            // Beside the three inputs: Servers, Windows, Menus, Paste (its room is kept without it), the touch mode, the options.
            val count = 6 + buttons.size
            // And the × at the right end.
            val minimum = buttonsBarMinimumDp(count + 1)
            val hasRoomForHideButton = maxWidth >= ((count + 2) * 46 + 116).dp
            when {
                maxWidth >= (minimum + TITLE_MINIMUM_DP).dp -> ButtonsRow(buttons) {
                    WindowTitle(Modifier.weight(1f))
                    if (hasRoomForHideButton) HideButton()
                }
                maxWidth >= minimum.dp -> ButtonsRow(buttons) { Spacer(Modifier.weight(1f)) }
                // A narrow phone: side by side without gaps.
                maxWidth >= buttonsBarMinimumDp(count + 1, spacing = 0).dp -> ButtonsRow(buttons, spacing = 0) { Spacer(Modifier.weight(1f)) }
                else -> Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                        ServersButton()
                        Switcher()
                        OptionsButton()
                        WindowTitle(Modifier.weight(1f))
                        StopButton()
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally),
                    ) { InputButtons(buttons) }
                }
            }
        }
    }
    if (isSwitcherOpen && snapshot != null) {
        WindowSwitcherSheet(model, onDismiss = { isSwitcherOpen = false })
    }
    if (isMenuOpen) RemoteMenuSheet(model, onDismiss = { isMenuOpen = false })
}

/** The touch mode's choices: this app's mode, and the default (what the bar's long press and the options' Touch page show). */
@Composable
private fun TouchMenuItems(model: ClientViewModel, onDismiss: () -> Unit) {
    // The mode of this window's app (checked only when the app has one of its own), or the default setting.
    CheckedItem(stringResource(R.string.touch_touch), model.appTouchMode == TouchMode.Touch) { onDismiss(); model.chooseAppTouchMode(TouchMode.Touch) }
    CheckedItem(stringResource(R.string.touch_trackpad), model.appTouchMode == TouchMode.Trackpad) {
        onDismiss()
        model.chooseAppTouchMode(TouchMode.Trackpad)
    }
    HorizontalDivider()
    val defaultName = stringResource(if (model.defaultTouchMode == TouchMode.Trackpad) R.string.touch_trackpad else R.string.touch_touch)
    CheckedItem(stringResource(R.string.touch_use_default, defaultName), model.appTouchMode == null) {
        onDismiss()
        model.chooseAppTouchMode(null)
    }
}

/** The buttons of the stage's bars are in the brand's blue, as the iPad's; a disabled one is faded by the button itself. */
@Composable
internal fun BrandContent(content: @Composable () -> Unit) =
    CompositionLocalProvider(LocalContentColor provides MaterialTheme.brand.brand, content = content)

/** A button of the stage that stays filled while it is on. */
@Composable
internal fun StageToggle(icon: ImageVector, label: String, isOn: Boolean, onToggle: () -> Unit) {
    Box(
        modifier = Modifier
            .size(StageButtonSize)
            // Not a circle: it would cut the corners of the filled shape below.
            .clip(BrandShapes.Medium)
            .toggleable(value = isOn, role = Role.Button, onValueChange = { onToggle() })
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier.size(width = 44.dp, height = 40.dp).background(if (isOn) MaterialTheme.brand.brand else Color.Transparent, BrandShapes.Medium),
            contentAlignment = Alignment.Center,
        ) { Icon(icon, contentDescription = null, tint = if (isOn) Color.White else LocalContentColor.current) }
    }
}

/**
 * The window's options (G-95): the rows, their order, submenus and states come from Rust (`stage_menu_rows`, the iPad's
 * `StageMenuLayout`, P-stage-menu); this gives them their words and pictures and does what they ask. A submenu takes the
 * place of the list, with a way back.
 */
@Composable
internal fun StageOptionsMenu(
    model: ClientViewModel,
    /** None while the controls ([ControlsOnlyScreen]) wait for a window. */
    windowId: UInt?,
    window: WindowSummary?,
    isOpen: Boolean,
    onDismiss: () -> Unit,
    onHide: () -> Unit,
    canResetZoom: Boolean,
    onResetZoom: () -> Unit,
    onManagePresets: () -> Unit,
    onInput: (StageInputButton) -> Unit,
    isInDeck: Boolean,
    /** The stage has or can have the drawn keyboard, whose layout the menu then offers. */
    canDrawKeyboard: Boolean = isInDeck || model.canSplitStage,
) {
    var submenu by remember { mutableStateOf<String?>(null) }
    // A menu opened again starts at the list.
    LaunchedEffect(isOpen) { if (isOpen) submenu = null }
    val isDisplay = window?.isDisplay == true
    DropdownMenu(expanded = isOpen, onDismissRequest = onDismiss) {
        if (!isOpen) return@DropdownMenu
        val isControlsOnly = model.controlsServerId != null
        // The picture and the files need a window without a status (locked, reconnecting): the iPad's rule.
        val hasStatus = model.snapshot?.windowStatuses?.any { it.windowId == windowId } == true
        val presets = remember(isOpen) { model.palettePresets() }
        val profiles = remember(isOpen) { model.gamepadProfiles() }
        val chosenProfile = model.gamepadProfileId()
        val rows = stageMenuRows(
            StageMenuContext(
                isModalOpen = false,
                hasWindow = window != null,
                isDisplay = isDisplay,
                isChild = window?.parentWindowId != null,
                canTakePicture = !hasStatus && !model.isTakingPicture && model.picture == null && model.snapshot?.canTakePictures == true,
                canSendFiles = !hasStatus && model.snapshot?.acceptsFileDrops == true,
                keepsRemoteSize = !isDisplay && model.stageWindowKeepsSize(),
                isZoomedIn = canResetZoom,
                appTouchIsTrackpad = model.appTouchMode?.let { it == TouchMode.Trackpad },
                usesLocalInputMethod = model.usesLocalInputMethod,
                canDrawKeyboard = canDrawKeyboard,
                screenKeyboardLayout = model.settings?.screenKeyboardLayout ?: KeyLayout.AUTOMATIC,
                screenKeyboardStyle = model.settings?.screenKeyboardStyle ?: ScreenKeyboardStyle.MAC,
                isPaletteFloating = model.paletteIsFloating,
                presets = presets.map { StageMenuChoice(it.id, it.id == model.palettePresetId) },
                showsOnScreenGamepad = model.showsVirtualGamepad,
                canSendAsController = model.hasVirtualGamepad(),
                sendsAsController = model.sendsControllerDirectly(),
                profiles = profiles.map { StageMenuChoice(it.id, it.id == chosenProfile) },
                hasWidgets = model.snapshot?.supportsWidgets == true,
                hasChosenWidgets = model.snapshot?.widgets?.chosenKeys?.isNotEmpty() == true,
                canSplitStage = model.canSplitStage,
                isStageSplit = isInDeck && !isControlsOnly,
                canUsePictureInPicture = model.canUsePictureInPicture,
                isControlsOnly = isControlsOnly,
            ),
        )
        val isWide = LocalConfiguration.current.screenWidthDp >= WIDE_SCREEN_DP
        val platform = stringResource(platformNameRes(model.snapshot?.platform))
        val defaultTouch = stringResource(if (model.defaultTouchMode == TouchMode.Trackpad) R.string.touch_trackpad else R.string.touch_touch)

        @Composable
        fun title(id: String): String = when {
            id.startsWith(PRESET_PREFIX) -> presets.firstOrNull { it.id == id.removePrefix(PRESET_PREFIX) }?.let { presetDisplayName(it.name, it.isBuiltIn) }.orEmpty()
            id.startsWith(PROFILE_PREFIX) ->
                profiles.firstOrNull { it.id == id.removePrefix(PROFILE_PREFIX) }?.let { gamepadProfileDisplayName(it.name, it.isBuiltIn) }.orEmpty()
            else -> when (id) {
                "stopViewing" -> stringResource(R.string.stop_viewing)
                "windowActions" -> stringResource(R.string.menu_window_actions)
                "picture" -> stringResource(R.string.window_picture_ellipsis)
                "sendFiles" -> stringResource(R.string.send_files_ellipsis)
                "keepSize" -> stringResource(R.string.window_size_keep)
                "showWholeWindow" -> stringResource(R.string.show_whole_window)
                "minimizeRemote" -> stringResource(R.string.menu_minimize_remote_on, platform)
                "closeRemote" -> stringResource(R.string.menu_close_remote_on, platform)
                "display" -> stringResource(R.string.settings_display)
                "toolbar" -> stringResource(R.string.hide_toolbar)
                "splitStage" -> stringResource(R.string.two_halves)
                "pictureInPicture" -> stringResource(R.string.picture_in_picture)
                "controlsOnly" -> stringResource(R.string.controls_only)
                "keyboard" -> stringResource(R.string.settings_keyboard)
                "touch" -> stringResource(R.string.touch_button)
                "touchOneFinger" -> stringResource(R.string.touch_touch)
                "touchTrackpad" -> stringResource(R.string.touch_trackpad)
                "touchDefault" -> stringResource(R.string.touch_use_default, defaultTouch)
                "keyPalette" -> stringResource(R.string.settings_key_palette)
                "floatKeyPalette" -> stringResource(R.string.palette_float)
                "managePresets" -> stringResource(R.string.palette_manage)
                "gameController" -> stringResource(R.string.gamepad_menu_title)
                "showOnScreenGamepad" -> stringResource(R.string.show_virtual_gamepad)
                "sendAsController" -> stringResource(R.string.gamepad_send_as_controller)
                "localInput" -> stringResource(R.string.local_input_method_title)
                in SCREEN_KEYBOARD_LAYOUT_ROWS -> stringResource(layoutNameResource(SCREEN_KEYBOARD_LAYOUT_ROWS.getValue(id)))
                in SCREEN_KEYBOARD_STYLE_ROWS -> SCREEN_KEYBOARD_STYLES.first { it.first == SCREEN_KEYBOARD_STYLE_ROWS[id] }.second
                // The headings of the rows after a separator.
                "separator:screenKeyboardLayout" -> stringResource(R.string.on_screen_keyboard)
                "separator:screenKeyboardStyle" -> stringResource(R.string.key_arrangement)
                "widgets" -> stringResource(R.string.widgets_show)
                "chooseWidgets" -> stringResource(R.string.widgets_choose)
                "servers" -> stringResource(R.string.menu_show_servers)
                "settings" -> stringResource(R.string.settings_ellipsis)
                "help" -> stringResource(R.string.menu_help)
                "shortcuts" -> stringResource(R.string.onboarding_gestures)
                "tutorial" -> stringResource(R.string.onboarding_show_tutorial)
                else -> id
            }
        }

        fun icon(id: String): ImageVector? = when (id) {
            "stopViewing" -> Icons.Filled.Close
            "windowActions" -> WindowsIcon
            "picture" -> Icons.Filled.Image
            "sendFiles" -> Icons.Filled.UploadFile
            "showWholeWindow" -> Icons.Filled.FitScreen
            "minimizeRemote" -> Icons.Filled.IndeterminateCheckBox
            "display" -> Icons.Filled.Monitor
            "toolbar" -> Icons.Filled.ExpandLess
            "splitStage" -> TwoHalvesIcon
            "pictureInPicture" -> Icons.Filled.PictureInPictureAlt
            "controlsOnly" -> Icons.Filled.SettingsRemote
            "touch" -> if (model.touchMode == TouchMode.Trackpad) Icons.Filled.Mouse else Icons.Filled.TouchApp
            "keyboard" -> Icons.Filled.Keyboard
            "keyPalette" -> Icons.Filled.KeyboardCommandKey
            "managePresets" -> Icons.AutoMirrored.Filled.ListAlt
            "gameController" -> Icons.Filled.SportsEsports
            "widgets", "chooseWidgets" -> Icons.Filled.Widgets
            "servers" -> ServersIcon
            "settings" -> Icons.Filled.Settings
            "help" -> Icons.AutoMirrored.Filled.HelpOutline
            "shortcuts" -> Icons.Filled.TouchApp
            "tutorial" -> Icons.AutoMirrored.Filled.HelpOutline
            else -> null
        }

        fun perform(id: String) {
            onDismiss()
            when {
                id.startsWith(PRESET_PREFIX) -> model.choosePalette(id.removePrefix(PRESET_PREFIX))
                id.startsWith(PROFILE_PREFIX) -> model.chooseGamepadProfile(id.removePrefix(PROFILE_PREFIX))
                else -> when (id) {
                    "stopViewing" -> windowId?.let { model.stopViewing(it) }
                    "picture" -> model.requestWindowPicture()
                    "sendFiles" -> model.pickFilesToSend()
                    // This window only: the setting "Window Size" is the default of the windows opened later.
                    "keepSize" -> model.setStageWindowKeepsSize(!model.stageWindowKeepsSize())
                    "showWholeWindow" -> onResetZoom()
                    "minimizeRemote" -> windowId?.let(model::minimizeRemote)
                    // Closing on the remote side is the whole action (as on the iPad): the window leaves the stage when the
                    // server reports it gone, so a save dialog stays reachable. A stop as well would drop the window's key
                    // first and the close would never be sent (see `closeFromButton`).
                    "closeRemote" -> if (isControlsOnly) {
                        model.snapshot?.windows?.remoteId(windowId)?.let(model::closeRemote)
                    } else {
                        windowId?.let { model.closeFromButton(it, forced = true) }
                    }
                    "toolbar" -> onHide()
                    "splitStage" -> onInput(StageInputButton.HANDHELD_MODE)
                    "pictureInPicture" -> model.enterPictureInPicture?.invoke()
                    "controlsOnly" -> if (isControlsOnly) model.leaveControlsOnly() else model.stageServerId?.let(model::startControlsOnly)
                    "touchOneFinger" -> model.chooseAppTouchMode(TouchMode.Touch)
                    "touchTrackpad" -> model.chooseAppTouchMode(TouchMode.Trackpad)
                    "touchDefault" -> model.chooseAppTouchMode(null)
                    "floatKeyPalette" -> model.setPaletteFloating(!model.paletteIsFloating, isKeyboardShown = false)
                    "managePresets" -> onManagePresets()
                    // As the button; Headless Mode's goes back to the trackpad.
                    "showOnScreenGamepad" ->
                        onInput(if (isControlsOnly && model.showsVirtualGamepad) StageInputButton.KEYBOARD_TRACKPAD else StageInputButton.GAMEPAD)
                    "sendAsController" -> model.setSendsControllerDirectly(!model.sendsControllerDirectly())
                    // A physical keyboard types with this device's input method, or sends its keys (A-43).
                    "localInput" -> model.chooseLocalInputMethod(!model.usesLocalInputMethod)
                    in SCREEN_KEYBOARD_LAYOUT_ROWS -> model.updateSettings { it.copy(screenKeyboardLayout = SCREEN_KEYBOARD_LAYOUT_ROWS.getValue(id)) }
                    in SCREEN_KEYBOARD_STYLE_ROWS -> model.updateSettings { it.copy(screenKeyboardStyle = SCREEN_KEYBOARD_STYLE_ROWS.getValue(id)) }
                    "widgets" -> model.toggleWidgets()
                    "chooseWidgets" -> model.stageServerId?.let { model.chooseWidgets(it, showsAfter = true) }
                    "servers" -> model.leaveStage()
                    // On a tablet the settings come over the window; on a phone they take the stage's place.
                    "settings" -> if (isWide) {
                        model.openSettingsOverStage()
                    } else {
                        model.leaveStage()
                        model.openSettings()
                    }
                    "shortcuts" -> model.isShortcutSheetShown = true
                    "tutorial" -> model.showWelcome()
                }
            }
        }

        @Composable
        fun leafRow(id: String, isEnabled: Boolean, isChecked: Boolean, isDestructive: Boolean, isCheckable: Boolean) {
            val color = if (isDestructive) MaterialTheme.colorScheme.error else androidx.compose.ui.graphics.Color.Unspecified
            DropdownMenuItem(
                leadingIcon = {
                    when {
                        isChecked -> Icon(Icons.Filled.Check, contentDescription = null)
                        id == "closeRemote" -> Icon(Icons.Filled.Cancel, contentDescription = null, tint = MaterialTheme.colorScheme.error)
                        else -> icon(id)?.let { Icon(it, contentDescription = null) } ?: if (isCheckable) Spacer(Modifier.size(24.dp)) else Unit
                    }
                },
                text = { Text(title(id), color = color) },
                enabled = isEnabled,
                onClick = { perform(id) },
            )
        }

        // Rows that show a check (and keep its place when off).
        val checkable = setOf("keepSize", "touchOneFinger", "touchTrackpad", "touchDefault", "floatKeyPalette", "showOnScreenGamepad", "sendAsController", "localInput") +
            SCREEN_KEYBOARD_LAYOUT_ROWS.keys + SCREEN_KEYBOARD_STYLE_ROWS.keys
        fun isCheckable(id: String) = id in checkable || id.startsWith(PRESET_PREFIX) || id.startsWith(PROFILE_PREFIX)

        val open = submenu?.let { id -> rows.firstOrNull { it.id == id && it.isSubmenu } }
        if (open == null) {
            rows.forEach { row ->
                when {
                    row.isSeparator -> HorizontalDivider()
                    row.isSubmenu -> SubmenuRow(icon(row.id) ?: Icons.Filled.Tune, title(row.id), isEnabled = row.isEnabled) { submenu = row.id }
                    else -> leafRow(row.id, row.isEnabled, row.isChecked, row.isDestructive, isCheckable(row.id))
                }
            }
        } else {
            BackRow(title(open.id)) { submenu = null }
            open.children.forEach { leaf ->
                if (leaf.isSeparator) MenuSeparator(title(leaf.id).takeIf { it != leaf.id }) else leafRow(leaf.id, leaf.isEnabled, leaf.isChecked, leaf.isDestructive, isCheckable(leaf.id))
            }
        }
    }
}

/** The rows that choose the keyboard drawn on the stage: its layout, and whose keys it has. */
private val SCREEN_KEYBOARD_LAYOUT_ROWS = mapOf(
    "screenKeyboardAutomatic" to KeyLayout.AUTOMATIC, "screenKeyboardJIS" to KeyLayout.JIS,
    "screenKeyboardANSI" to KeyLayout.ANSI, "screenKeyboardISO" to KeyLayout.ISO,
)
private val SCREEN_KEYBOARD_STYLE_ROWS = mapOf("screenKeyboardMac" to ScreenKeyboardStyle.MAC, "screenKeyboardWindows" to ScreenKeyboardStyle.WINDOWS)

/** A line between rows, with the heading of those after it when they have one. */
@Composable
private fun MenuSeparator(heading: String?) {
    HorizontalDivider()
    if (heading != null) {
        Text(
            heading,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
        )
    }
}

private const val PRESET_PREFIX = "preset:"
private const val PROFILE_PREFIX = "profile:"

/** A row that opens a submenu: a chevron at its end. */
@Composable
private fun SubmenuRow(icon: ImageVector, label: String, isEnabled: Boolean = true, onClick: () -> Unit) {
    DropdownMenuItem(
        leadingIcon = { Icon(icon, contentDescription = null) },
        text = { Text(label) },
        trailingIcon = { Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null) },
        enabled = isEnabled,
        onClick = onClick,
    )
}

/** The first row of a submenu: its name, and the way back to the list. */
@Composable
private fun BackRow(title: String, onClick: () -> Unit) {
    DropdownMenuItem(
        leadingIcon = { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = stringResource(R.string.menu_back)) },
        text = { Text(title, fontWeight = FontWeight.SemiBold) },
        onClick = onClick,
    )
    HorizontalDivider()
}

@Composable
private fun CheckedItem(label: String, isChecked: Boolean, onClick: () -> Unit) {
    DropdownMenuItem(
        text = { Text(label) },
        leadingIcon = { if (isChecked) Icon(Icons.Filled.Check, contentDescription = null) else Spacer(Modifier.size(24.dp)) },
        onClick = onClick,
    )
}

/** The width, in dp, from which a sheet of the stage is a dialog of limited width instead of a sheet over the whole width. */
private const val WIDE_SCREEN_DP = 600

/** While this is in the composition a sheet or a dialog is over the stage: Picture in Picture does not start by itself. */
@Composable
internal fun StageSheetMark(model: ClientViewModel) {
    DisposableEffect(model) {
        model.noteStageSheet(true)
        onDispose { model.noteStageSheet(false) }
    }
}

/**
 * What the iPad shows as a popover or a sheet: on a wide screen a dialog no wider than a phone, in the middle (a sheet
 * over the whole width of a tablet is a long way from the button that opened it), elsewhere a bottom sheet.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AdaptiveSheet(onDismiss: () -> Unit, content: @Composable () -> Unit) {
    if (LocalConfiguration.current.screenWidthDp >= WIDE_SCREEN_DP) {
        Dialog(onDismissRequest = onDismiss) {
            Surface(
                shape = BrandShapes.Card,
                color = BottomSheetDefaults.ContainerColor,
                modifier = Modifier.widthIn(max = 420.dp).heightIn(max = 560.dp),
            ) { content() }
        }
    } else {
        ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) { content() }
    }
}

/**
 * The windows that are open here, by app and server ("app — server": the same app on two servers is two apps, as on the
 * iPad), the one on the stage checked; choosing one puts it on the stage (the others stay open), a swipe or a long press
 * stops viewing it.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
private fun WindowSwitcherSheet(model: ClientViewModel, onDismiss: () -> Unit) {
    StageSheetMark(model)
    AdaptiveSheet(onDismiss) {
        val open = model.openWindows()
        val groups = open.groupBy { it.serverId to it.window.appName }
        LazyColumn(modifier = Modifier.navigationBarsPadding(), contentPadding = androidx.compose.foundation.layout.PaddingValues(bottom = 16.dp)) {
            item {
                Text(
                    stringResource(R.string.windows_title),
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                )
            }
            groups.forEach { (group, windows) ->
                item(key = "app-${group.first}-${group.second}") {
                    Text(
                        listOf(group.second, windows.first().serverName.ifEmpty { null }).filterNotNull().joinToString(" — "),
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                    )
                }
                items(windows, key = { "${it.serverId}-${it.window.windowId}" }) { entry ->
                    val window = entry.window
                    var isRowMenuOpen by remember { mutableStateOf(false) }
                    val stop = {
                        model.stopViewing(window.stageId, entry.serverId)
                        // The last open window going away leaves nothing to switch between.
                        if (open.size <= 1) onDismiss()
                    }
                    // A swipe to the start stops viewing the window, as the iPad's swipe action does.
                    val swipe = rememberSwipeToDismissBoxState()
                    LaunchedEffect(swipe.currentValue) { if (swipe.currentValue == SwipeToDismissBoxValue.EndToStart) stop() }
                    SwipeToDismissBox(
                        state = swipe,
                        enableDismissFromStartToEnd = false,
                        backgroundContent = {
                            Box(
                                modifier = Modifier.fillMaxSize().background(MaterialTheme.brand.danger).padding(horizontal = 20.dp),
                                contentAlignment = Alignment.CenterEnd,
                            ) {
                                Text(stringResource(R.string.menu_swipe_stop), color = Color.White, fontWeight = FontWeight.SemiBold)
                            }
                        },
                    ) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 52.dp)
                                .background(BottomSheetDefaults.ContainerColor)
                                .combinedClickable(
                                    onClick = { onDismiss(); model.switchStage(entry.serverId, window.stageId) },
                                    onLongClick = { isRowMenuOpen = true },
                                )
                                .padding(start = 16.dp, end = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                window.title.ifBlank { window.appName },
                                style = MaterialTheme.typography.bodyLarge,
                                maxLines = 1,
                                modifier = Modifier.weight(1f),
                            )
                            if (entry.serverId == model.stageServerId && window.stageId == model.stageWindowId) {
                                Icon(Icons.Filled.Check, contentDescription = null, tint = MaterialTheme.brand.brand)
                            }
                            IconButton(onClick = stop) {
                                Icon(
                                    Icons.Filled.Close,
                                    contentDescription = stringResource(R.string.menu_stop_viewing),
                                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                            DropdownMenu(expanded = isRowMenuOpen, onDismissRequest = { isRowMenuOpen = false }) {
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.menu_stop_viewing)) },
                                    onClick = {
                                        isRowMenuOpen = false
                                        stop()
                                    },
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

/**
 * The remote app's menu bar in a sheet (the iPhone's `RemoteMenuButton`): a list of titles, a submenu pushed over it with a
 * way back, the shortcut at the end of a row in the Mac's symbols. Choosing an item presses it on the server.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun RemoteMenuSheet(model: ClientViewModel, onDismiss: () -> Unit) {
    StageSheetMark(model)
    var path by remember { mutableStateOf(listOf<MenuStep>()) }
    // Read again whenever the server sends a menu.
    val revision = model.snapshot?.menuRevision
    val entries = remember(path, revision) { model.menuEntries(path) }
    // A Windows server opens menus on demand: it is told to collapse what the sheet opened when the sheet goes (A-37).
    DisposableEffect(Unit) { onDispose { model.closeMenu() } }
    AdaptiveSheet(onDismiss) {
        Column(modifier = Modifier.navigationBarsPadding()) {
            Row(modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                if (path.isNotEmpty()) {
                    IconButton(onClick = { path = path.dropLast(1) }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = stringResource(R.string.menu_back))
                    }
                } else {
                    Spacer(Modifier.width(8.dp))
                }
                Text(
                    path.lastOrNull()?.title ?: stringResource(R.string.menus_title),
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                )
            }
            LazyColumn(contentPadding = androidx.compose.foundation.layout.PaddingValues(bottom = 16.dp)) {
                items(entries, key = { "${it.index}-${it.title}" }) { entry ->
                    MenuRow(entry) {
                        val step = MenuStep(entry.index, entry.title)
                        if (entry.hasSubmenu) {
                            model.refreshMenu(path + step)
                            path = path + step
                        } else {
                            model.pressMenuItem(path + step)
                            onDismiss()
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun MenuRow(entry: MenuEntry, onClick: () -> Unit) {
    if (entry.isSeparator) {
        HorizontalDivider(modifier = Modifier.padding(vertical = 4.dp))
        return
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clickable(enabled = entry.isEnabled, onClick = onClick)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(modifier = Modifier.size(24.dp), contentAlignment = Alignment.Center) {
            if (entry.isChecked) Icon(Icons.Filled.Check, contentDescription = null, tint = MaterialTheme.brand.brand, modifier = Modifier.size(18.dp))
        }
        Text(
            entry.title,
            style = MaterialTheme.typography.bodyLarge,
            color = if (entry.isEnabled) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.4f),
            maxLines = 1,
            modifier = Modifier.weight(1f),
        )
        if (entry.shortcut.isNotEmpty()) {
            Text(
                entry.shortcut,
                style = MaterialTheme.typography.bodyMedium,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (entry.hasSubmenu) Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** While the bar is hidden: a faint handle at the top that brings it back. */
@Composable
fun BoxScope.ToolbarHandle(onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .align(Alignment.TopCenter)
            .padding(top = 4.dp)
            .clip(RoundedCornerShape(50))
            .background(Color.Black.copy(alpha = 0.35f))
            .clickable(onClick = onClick)
            .padding(horizontal = 20.dp, vertical = 4.dp),
    ) {
        Icon(Icons.Filled.KeyboardArrowDown, contentDescription = stringResource(R.string.show_toolbar), tint = Color.White.copy(alpha = 0.9f))
    }
}

/** The statistics of the window in a corner of the stage (the setting's position): a small monospaced capsule. */
@Composable
fun BoxScope.StatisticsOverlay(
    text: String,
    severity: OverlaySeverity,
    corner: StatisticsCorner,
    obscuredDp: Float,
    isDetailed: Boolean = false,
) {
    val alignment = when (corner) {
        StatisticsCorner.TOP_LEADING -> Alignment.TopStart
        StatisticsCorner.TOP_TRAILING -> Alignment.TopEnd
        StatisticsCorner.BOTTOM_LEADING -> Alignment.BottomStart
        StatisticsCorner.BOTTOM_TRAILING -> Alignment.BottomEnd
    }
    val isBottom = corner == StatisticsCorner.BOTTOM_LEADING || corner == StatisticsCorner.BOTTOM_TRAILING
    val isSingleLine = !isDetailed && !text.contains('\n')
    val textColor = when (severity) {
        OverlaySeverity.NORMAL -> Color.White
        OverlaySeverity.WARNING -> Color(0xFFFFB020)
        OverlaySeverity.CRITICAL -> Color(0xFFFF6B5B)
    }
    Text(
        text,
        modifier = Modifier
            .align(alignment)
            .padding(start = 8.dp, top = 8.dp, end = 8.dp, bottom = if (isBottom) (obscuredDp + 8f).dp else 8.dp)
            .clip(if (isSingleLine) RoundedCornerShape(50) else RoundedCornerShape(8.dp))
            .background(Color.Black.copy(alpha = 0.55f))
            .padding(horizontal = 8.dp, vertical = 4.dp),
        color = textColor,
        fontFamily = FontFamily.Monospace,
        fontSize = 11.sp,
    )
}
