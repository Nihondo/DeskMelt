package com.dmng.deskmelt.android

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.Dns
import androidx.compose.material.icons.filled.DragIndicator
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.SportsEsports
import androidx.compose.material.icons.filled.KeyboardCommandKey
import androidx.compose.material.icons.filled.Lightbulb
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.QrCode2
import androidx.compose.material.icons.filled.TouchApp
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material.icons.filled.ViewDay
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties

/** One page of the welcome tutorial: a symbol, a heading and a sentence or two, and buttons drawn under them with their names. */
/** [icon] null shows the app icon (the first page, as on the iPad). */
private data class WelcomePage(val icon: ImageVector?, val title: Int, val text: Int, val legend: List<Pair<ImageVector, Int>> = emptyList())

/**
 * The stage's toolbar from left to right and the handle that brings it back (`StageToolbar`, `ToolbarHandle`): the icon, the
 * name and what it does. The tutorial's picture and the gesture list's section use it (the iPad's `toolbarButtons`, G-80 / A-54).
 */
private val TOOLBAR_BUTTONS = listOf(
    Triple(ServersIcon, R.string.stage_servers, R.string.gesture_servers_action),
    Triple(WindowsIcon, R.string.windows_title, R.string.gesture_windows_action),
    Triple(Icons.Filled.Menu, R.string.menus_title, R.string.gesture_menus_action),
    Triple(Icons.Filled.ContentPaste, R.string.stage_paste, R.string.gesture_paste_action),
    Triple(Icons.Filled.Keyboard, R.string.stage_keyboard, R.string.gesture_keyboard_action),
    Triple(KeyboardTrackpadIcon, R.string.keyboard_and_trackpad, R.string.gesture_split_action),
    Triple(Icons.Filled.SportsEsports, R.string.on_screen_game_pad, R.string.gesture_pad_action),
    Triple(Icons.Filled.TouchApp, R.string.touch_button, R.string.gesture_touch_action),
    Triple(Icons.Filled.MoreVert, R.string.window_options, R.string.gesture_options_action),
    Triple(Icons.Filled.KeyboardArrowUp, R.string.hide_toolbar, R.string.gesture_hide_action),
    Triple(Icons.Filled.Close, R.string.stop_viewing, R.string.gesture_stop_action),
    Triple(Icons.Filled.KeyboardArrowDown, R.string.gesture_handle, R.string.gesture_handle_action),
)

/** Only a tablet has the room for the two halves, and the button of what is in the lower one. */
@Composable
private fun isOnThisToolbar(name: Int?): Boolean = name != R.string.keyboard_and_trackpad || LocalConfiguration.current.smallestScreenWidthDp >= 600

/** The iPad's five pages (`WelcomeView` with the stage style), in its order and wording. */
private val WELCOME_PAGES = listOf(
    WelcomePage(null, R.string.onboarding_welcome_title, R.string.onboarding_welcome_text),
    WelcomePage(Icons.Filled.Dns, R.string.onboarding_server_title, R.string.onboarding_server_text),
    WelcomePage(Icons.Filled.QrCode2, R.string.onboarding_add_title, R.string.onboarding_add_text),
    WelcomePage(Icons.Filled.TouchApp, R.string.onboarding_open_title, R.string.onboarding_open_text),
    WelcomePage(Icons.Filled.ViewDay, R.string.onboarding_toolbar_title, R.string.onboarding_toolbar_text,
        TOOLBAR_BUTTONS.map { (icon, name, _) -> icon to name }),
)

/**
 * The welcome tutorial (A-53, the iPad's `WelcomeView`): what DeskMelt does, how a server is installed and added, and how a
 * window is opened. It comes up at launch while the setting asks for it (`OnboardingRule`), and from the stage's "…" menu and
 * Settings › General at any time. Every page has "Don't show this again"; the last one offers "Add Server…".
 */
@Composable
fun WelcomeDialog(showsAgainAtLaunch: Boolean, onAddServer: () -> Unit, onClose: (showsAgainAtLaunch: Boolean) -> Unit) {
    var page by rememberSaveable { mutableIntStateOf(0) }
    var isDontShowAgainChecked by rememberSaveable { mutableStateOf(!showsAgainAtLaunch) }
    val close = { onClose(!isDontShowAgainChecked) }
    // Back closes it as Close does; a tap outside does not (the iPad's `interactiveDismissDisabled`).
    Dialog(onDismissRequest = close, properties = DialogProperties(dismissOnClickOutside = false, usePlatformDefaultWidth = false)) {
        Surface(
            shape = RoundedCornerShape(20.dp),
            color = MaterialTheme.colorScheme.surface,
            modifier = Modifier.widthIn(max = 520.dp).padding(24.dp).testTag("WelcomeDialog"),
        ) {
            // A handheld held sideways (the Retroid: about 430 dp high) leaves the picture out, as an iPhone does: the text
            // then has the room.
            val isCompactHeight = LocalConfiguration.current.screenHeightDp < 480
            Column(
                modifier = Modifier.padding(if (isCompactHeight) 20.dp else 28.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(if (isCompactHeight) 12.dp else 18.dp),
            ) {
                // The page scrolls when it is taller than the room above the buttons; the buttons and "Don't show this again"
                // stay in sight under it (the iPad's `WelcomeView`).
                Column(
                    modifier = Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(if (isCompactHeight) 12.dp else 18.dp),
                ) {
                    val item = WELCOME_PAGES[page]
                    val icon = item.icon
                    if (!isCompactHeight) {
                        if (icon == null) {
                            AppIcon(size = 104.dp)
                        } else {
                            Box(
                                modifier = Modifier.size(104.dp).clip(RoundedCornerShape(24.dp)).background(MaterialTheme.brand.gradient),
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(icon, contentDescription = null, tint = Color.White, modifier = Modifier.size(52.dp))
                            }
                        }
                    }
                    Text(
                        stringResource(item.title),
                        style = MaterialTheme.typography.headlineSmall,
                        fontWeight = FontWeight.Bold,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.testTag("WelcomeTitle"),
                    )
                    // The same room on every page, so that the buttons below stay where they are while paging.
                    Text(
                        stringResource(item.text),
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        textAlign = TextAlign.Center,
                        minLines = 4,
                    )
                    if (item.legend.isNotEmpty()) ToolbarPicture(item.legend.filter { (_, name) -> isOnThisToolbar(name) })
                    val pageLabel = stringResource(R.string.onboarding_page, page + 1, WELCOME_PAGES.size)
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        modifier = Modifier.semantics(mergeDescendants = true) { contentDescription = pageLabel },
                    ) {
                        WELCOME_PAGES.indices.forEach { index ->
                            Box(
                                Modifier.size(7.dp).background(
                                    if (index == page) MaterialTheme.brand.brand else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.2f),
                                    CircleShape,
                                ),
                            )
                        }
                    }
                }
                Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    if (page > 0) {
                        TextButton(onClick = { page -= 1 }, modifier = Modifier.testTag("WelcomeBack")) { Text(stringResource(R.string.menu_back)) }
                    } else {
                        TextButton(onClick = close, modifier = Modifier.testTag("WelcomeClose")) { Text(stringResource(R.string.onboarding_close)) }
                    }
                    Spacer(Modifier.weight(1f))
                    if (page < WELCOME_PAGES.lastIndex) {
                        BrandButton(onClick = { page += 1 }, modifier = Modifier.testTag("WelcomeNext")) { Text(stringResource(R.string.onboarding_next)) }
                    } else {
                        TextButton(onClick = close, modifier = Modifier.testTag("WelcomeFinish")) { Text(stringResource(R.string.onboarding_close)) }
                        BrandButton(onClick = {
                            close()
                            onAddServer()
                        }, modifier = Modifier.testTag("WelcomeAddServer")) { Text(stringResource(R.string.onboarding_add_server)) }
                    }
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 44.dp)
                        .clickable(role = Role.Checkbox) { isDontShowAgainChecked = !isDontShowAgainChecked }
                        .testTag("WelcomeDontShowAgain"),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.Center,
                ) {
                    Checkbox(checked = isDontShowAgainChecked, onCheckedChange = null)
                    Spacer(Modifier.size(8.dp))
                    Text(stringResource(R.string.onboarding_dont_show_again), style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
    }
}

/** The toolbar's buttons in a band, each with its name under it, four to a row (the iPad's `WelcomeView.legend`). */
@Composable
private fun ToolbarPicture(items: List<Pair<ImageVector, Int>>) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surfaceContainerHigh, RoundedCornerShape(14.dp))
            .padding(12.dp)
            .testTag("WelcomeToolbarPicture"),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        items.chunked(4).forEach { row ->
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                row.forEach { (icon, name) ->
                    Column(modifier = Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                        Icon(icon, contentDescription = null, tint = MaterialTheme.brand.brand, modifier = Modifier.size(24.dp))
                        Spacer(Modifier.size(4.dp))
                        Text(
                            stringResource(name),
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            textAlign = TextAlign.Center,
                            maxLines = 3,
                        )
                    }
                }
                repeat(4 - row.size) { Spacer(Modifier.weight(1f)) }
            }
        }
    }
}

/** A hint's heading and text, by its name (`dm_client_core::onboarding::Hint::name`); null for a hint this client has not. */
private fun hintStrings(name: String): Pair<Int, Int>? = when (name) {
    "stage.firstOpen" -> R.string.hint_stage_title to R.string.hint_stage_text
    "keyPalette.firstShow" -> R.string.hint_palette_title to R.string.hint_palette_text
    "server.firstShow" -> R.string.hint_server_title to R.string.hint_server_text
    else -> null
}

/**
 * A hint shown once (the iPad's `HintCallout`): a heading, a sentence or two, "Gestures & Buttons" (when [onShowShortcuts] is
 * given) and "OK". Over the stage, or over a server's screen.
 */
@Composable
fun HintCard(name: String, onShowShortcuts: (() -> Unit)?, onDismiss: () -> Unit, modifier: Modifier = Modifier) {
    val (title, text) = hintStrings(name) ?: return
    DeskMeltCard(modifier = modifier.widthIn(max = 380.dp).testTag("HintCallout")) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(Icons.Filled.Lightbulb, contentDescription = null, tint = MaterialTheme.brand.brand)
            Text(stringResource(title), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, color = MaterialTheme.brand.brand)
        }
        Spacer(Modifier.size(10.dp))
        Text(stringResource(text), style = MaterialTheme.typography.bodyMedium)
        Spacer(Modifier.size(10.dp))
        Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Spacer(Modifier.weight(1f))
            if (onShowShortcuts != null) {
                TextButton(onClick = onShowShortcuts, modifier = Modifier.testTag("HintShortcuts")) { Text(stringResource(R.string.onboarding_gestures)) }
            }
            BrandButton(onClick = onDismiss, modifier = Modifier.testTag("HintOK")) { Text(stringResource(R.string.ok)) }
        }
    }
}

/** One row of the gesture list: the gesture or the button's name (or keys drawn as key caps, such as the modifiers), what it does, and the button's icon. */
private data class GestureRow(val name: Int?, val action: Int, val icon: ImageVector? = null, val caps: List<String> = emptyList())

/** A group of the gesture list: its title and rows. */
private data class GestureSection(val title: Int, val rows: List<GestureRow>)

/** The iPad's `ShortcutSheetSection.stageGestures`, in its order (G-80 / A-54: the toolbar and the key palette with icons). */
private val GESTURE_SECTIONS = listOf(
    GestureSection(R.string.touch_touch, listOf(
        GestureRow(R.string.gesture_tap, R.string.gesture_click_finger),
        GestureRow(R.string.gesture_drag_one, R.string.gesture_scroll),
        GestureRow(R.string.gesture_hold_lift, R.string.gesture_right_click),
        GestureRow(R.string.gesture_tap_two, R.string.gesture_right_click),
        GestureRow(R.string.gesture_hold_move, R.string.gesture_drag),
        GestureRow(R.string.gesture_pinch, R.string.gesture_zoom),
        GestureRow(R.string.gesture_drag_two, R.string.gesture_move_view),
        GestureRow(R.string.gesture_swipe_three_up, R.string.gesture_show_widgets),
    )),
    GestureSection(R.string.touch_trackpad, listOf(
        GestureRow(R.string.gesture_drag_one, R.string.gesture_move_cursor),
        GestureRow(R.string.gesture_tap, R.string.gesture_click_cursor),
        GestureRow(R.string.gesture_tap_drag, R.string.gesture_drag),
        GestureRow(R.string.gesture_hold_lift, R.string.gesture_right_click_cursor),
        GestureRow(R.string.gesture_tap_two, R.string.gesture_right_click_cursor),
        GestureRow(R.string.gesture_drag_two, R.string.gesture_scroll),
        GestureRow(R.string.gesture_swipe_three_up, R.string.gesture_show_widgets),
        GestureRow(R.string.gesture_mouse, R.string.gesture_mouse_action),
    )),
    GestureSection(R.string.gesture_toolbar, TOOLBAR_BUTTONS.map { (icon, name, action) -> GestureRow(name, action, icon) }),
    GestureSection(R.string.gesture_palette, listOf(
        GestureRow(R.string.gesture_palette_keys, R.string.gesture_palette_action, Icons.Filled.Keyboard),
        GestureRow(null, R.string.gesture_modifiers_action, Icons.Filled.KeyboardCommandKey, caps = listOf("⌃", "⌥", "⇧", "⌘")),
        GestureRow(R.string.palette_key_presets, R.string.gesture_presets_action, Icons.Filled.Tune),
        GestureRow(R.string.gesture_grip, R.string.gesture_move_palette_action, Icons.Filled.DragIndicator),
        GestureRow(null, R.string.gesture_fold_action, Icons.Filled.KeyboardArrowDown),
    )),
)

/**
 * The list of the stage's gestures and buttons (the iPad's `ShortcutSheetView`), from the stage's "⋮" menu and the hints. Its
 * height follows its rows up to 640 dp, past which it scrolls (G-80).
 */
@Composable
fun ShortcutSheet(onDismiss: () -> Unit) {
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(
            shape = RoundedCornerShape(20.dp),
            color = MaterialTheme.colorScheme.surfaceContainerLow,
            modifier = Modifier.widthIn(max = 560.dp).padding(24.dp).heightIn(max = 640.dp).testTag("ShortcutSheet"),
        ) {
            Column {
                Row(modifier = Modifier.fillMaxWidth().padding(start = 20.dp, end = 8.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(stringResource(R.string.onboarding_gestures), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
                    TextButton(onClick = onDismiss, modifier = Modifier.testTag("ShortcutSheetDone")) { Text(stringResource(R.string.settings_close)) }
                }
                Column(
                    modifier = Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(20.dp),
                ) {
                    GESTURE_SECTIONS.forEach { section ->
                        SettingsGroup(header = stringResource(section.title)) {
                            section.rows.filter { isOnThisToolbar(it.name) }.forEachIndexed { index, row ->
                                if (index > 0) RowDivider()
                                Row(
                                    modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 16.dp, vertical = 8.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                                ) {
                                    row.icon?.let { Icon(it, contentDescription = null, tint = MaterialTheme.brand.brand, modifier = Modifier.size(22.dp)) }
                                    Text(stringResource(row.action), style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                                    if (row.caps.isNotEmpty()) {
                                        // The keys as the settings draw them (iPad: `KeyCapView`).
                                        val spoken = row.caps.joinToString(" ")
                                        Row(
                                            horizontalArrangement = Arrangement.spacedBy(2.dp),
                                            modifier = Modifier.clearAndSetSemantics { contentDescription = spoken },
                                        ) { row.caps.forEach { KeyCapChip(it, isCompact = true) } }
                                    } else {
                                        Text(
                                            row.name?.let { stringResource(it) }.orEmpty(),
                                            style = MaterialTheme.typography.bodyMedium,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                            textAlign = TextAlign.End,
                                            // The name is short: the room goes to what the row does.
                                            modifier = Modifier.widthIn(max = 200.dp),
                                        )
                                    }
                                }
                            }
                        }
                    }
                    Spacer(Modifier.size(4.dp))
                }
            }
        }
    }
}
