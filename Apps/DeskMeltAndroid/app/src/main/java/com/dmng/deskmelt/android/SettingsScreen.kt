package com.dmng.deskmelt.android

import android.content.ClipData
import android.content.ClipboardManager
import android.media.MediaCodecList
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.BarChart
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Dns
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.Monitor
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.TouchApp
import androidx.compose.material.icons.filled.Apps
import androidx.compose.material.icons.filled.SportsEsports
import androidx.compose.material.icons.filled.UnfoldMore
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import java.text.DateFormat
import java.util.Date
import kotlin.math.roundToInt
import uniffi.dm_android.KeyLayout
import uniffi.dm_android.KeyboardIdentified
import uniffi.dm_android.SoundMode
import uniffi.dm_android.StatisticsCorner
import uniffi.dm_android.protocolVersion

/** The pages of the settings (the iPad's `ClientSettingsView` list): each has its own screen, as a navigation link does. */
private enum class SettingsPage(val icon: ImageVector) {
    General(Icons.Filled.Settings),
    Keyboard(Icons.Filled.Keyboard),
    Touch(Icons.Filled.TouchApp),
    GameController(Icons.Filled.SportsEsports),
    AppSettings(Icons.Filled.Apps),
    Display(Icons.Filled.Monitor),
    Statistics(Icons.Filled.BarChart),
    Servers(Icons.Filled.Dns),
    About(Icons.Filled.Info),
}

@Composable
private fun SettingsPage.title(): String = stringResource(
    when (this) {
        SettingsPage.General -> R.string.settings_general
        SettingsPage.Keyboard -> R.string.settings_keyboard
        SettingsPage.Touch -> R.string.settings_touch
        SettingsPage.GameController -> R.string.gamepad_menu_title
        SettingsPage.AppSettings -> R.string.settings_app_settings
        SettingsPage.Display -> R.string.settings_display
        SettingsPage.Statistics -> R.string.settings_statistics
        SettingsPage.Servers -> R.string.settings_servers
        SettingsPage.About -> R.string.settings_about
    },
)

/**
 * The settings (A-12, A-21), laid out like the iPad's `ClientSettingsView`: a list of pages (general, keyboard, display,
 * servers, about), each page a grouped form whose rows pick a value from a menu or switch it, with a note under the group.
 * Each choice is kept at once (`ClientViewModel.updateSettings`, `settings.json`). Only what this client does is here: the
 * clipboard, files, notifications and the video quality come with their features.
 */
/** The settings in a dialog over the stage (a tablet: the window stays where it is while the settings are changed). */
@Composable
fun StageSettingsDialog(model: ClientViewModel) {
    Dialog(onDismissRequest = { model.closeSettingsOverStage() }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(
            shape = BrandShapes.Card,
            color = MaterialTheme.colorScheme.background,
            modifier = Modifier.widthIn(max = 560.dp).fillMaxWidth(0.92f).fillMaxHeight(0.9f),
        ) { SettingsScreen(model, onBack = { model.closeSettingsOverStage() }) }
    }
}

@Composable
fun SettingsScreen(model: ClientViewModel, onBack: () -> Unit) {
    val settings = model.settings ?: return
    // Opened from the key palette's menu ("Manage Presets…"): straight to the editor's list (Touch › Key Palette).
    val isForKeyPalette = rememberSaveable { model.consumeKeyPaletteStart() }
    var page by rememberSaveable { mutableStateOf<SettingsPage?>(if (isForKeyPalette) SettingsPage.Touch else null) }
    // Inside Touch › Key Palette (A-18b) and Game Controller › a profile (G-95): the route of the editor, null while the
    // page itself is shown.
    var paletteRoute by rememberSaveable { mutableStateOf<String?>(if (isForKeyPalette) PaletteRoute.LIST else null) }
    // Inside App Settings › an app (G-95): its key and name, null while the list is shown.
    var appKey by rememberSaveable { mutableStateOf<String?>(null) }
    var appName by rememberSaveable { mutableStateOf("") }
    // Inside Keyboard › Key Mapping (A-44).
    var isKeyRemap by rememberSaveable { mutableStateOf(false) }
    var remapRevision by remember { mutableIntStateOf(0) }
    val store = model.settingsStore
    // Raised by every change the key palette's editor makes (it and the title read the store again).
    var paletteRevision by remember { mutableIntStateOf(0) }
    // Back from a page goes to the list, from the key palette's pages to the one before; the activity's handler (back to
    // where the settings were opened) is for the list.
    val goBack = {
        val route = paletteRoute
        when {
            isKeyRemap -> isKeyRemap = false
            appKey != null -> appKey = null
            // The profiles' list is the Game Controller page itself.
            route != null -> paletteRoute = PaletteRoute.parent(route).takeUnless { it == PaletteRoute.LIST && page == SettingsPage.GameController }
            page != null -> page = null
            else -> onBack()
        }
    }
    BackHandler(enabled = page != null) { goBack() }
    Column(modifier = Modifier.fillMaxSize()) {
        ScreenTopBar(
            title = when {
                isKeyRemap -> stringResource(R.string.settings_key_remap)
                appKey != null -> appName
                paletteRoute != null && store != null -> paletteRouteTitle(store, paletteRoute!!, paletteRevision)
                else -> page?.title() ?: stringResource(R.string.settings_title)
            },
            onBack = { goBack() },
        )
        // Each page starts at its top, whatever the one before was scrolled to.
        val listState = rememberLazyListState()
        LaunchedEffect(page, paletteRoute, appKey) { listState.scrollToItem(0) }
        LazyColumn(
            state = listState,
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            when (page) {
                null -> item { PageList(onOpen = { page = it }) }
                SettingsPage.General -> item { GeneralPage(model, settings.sound) }
                SettingsPage.Keyboard -> item {
                    if (isKeyRemap && store != null) {
                        KeyRemapSettings(store, settings.keyboardLayout, remapRevision, onChanged = { remapRevision += 1 })
                    } else {
                        KeyboardPage(model, settings.keyboardLayout, onOpenKeyRemap = { isKeyRemap = true })
                    }
                }
                SettingsPage.Touch -> item {
                    val route = paletteRoute
                    if (route != null && store != null) {
                        KeyPaletteSettings(store, route, paletteRevision, onChanged = { paletteRevision += 1 }, onRoute = { paletteRoute = it })
                    } else {
                        TouchPage(model, onOpenPalette = { paletteRoute = PaletteRoute.LIST })
                    }
                }
                SettingsPage.GameController -> item {
                    val route = paletteRoute
                    if (store == null) return@item
                    if (route != null) {
                        KeyPaletteSettings(store, route, paletteRevision, onChanged = { paletteRevision += 1 }, onRoute = { next ->
                            paletteRoute = next.takeUnless { it == PaletteRoute.LIST }
                        })
                    } else {
                        GameControllerPage(store, paletteRevision, onRoute = { paletteRoute = it }, onChanged = { paletteRevision += 1 })
                    }
                }
                SettingsPage.AppSettings -> item {
                    val key = appKey
                    if (store == null) return@item
                    if (key != null) {
                        AppControlsContent(model, AppTarget(key, appName), onManage = {
                            appKey = null
                            page = SettingsPage.Touch
                            paletteRoute = PaletteRoute.LIST
                        })
                    } else {
                        AppSettingsPage(store, paletteRevision, onOpen = { app ->
                            appName = app.name
                            appKey = app.key
                        }, onChanged = { paletteRevision += 1 })
                    }
                }
                SettingsPage.Display -> item { DisplayPage(model) }
                SettingsPage.Statistics -> item { StatisticsPage(model) }
                SettingsPage.Servers -> item { ServersPage(model) }
                SettingsPage.About -> item { AboutPage() }
            }
        }
    }
}

@Composable
private fun PageList(onOpen: (SettingsPage) -> Unit) {
    DeskMeltCard(modifier = Modifier.fillMaxWidth(), contentPadding = 0.dp) {
        SettingsPage.entries.forEachIndexed { index, entry ->
            if (index > 0) HorizontalDivider(color = MaterialTheme.brand.cardBorder, modifier = Modifier.padding(start = 52.dp))
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 52.dp)
                    .clickable(role = Role.Button) { onOpen(entry) }
                    .padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Icon(entry.icon, contentDescription = null, tint = MaterialTheme.brand.brand, modifier = Modifier.size(24.dp))
                Text(entry.title(), style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun GeneralPage(model: ClientViewModel, sound: SoundMode) {
    val settings = model.settings ?: return
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        SettingsGroup(footer = stringResource(R.string.sound_footer)) {
            ThumbnailChoices(title = stringResource(R.string.sound_title), options = listOf(
                ThumbnailOption(SoundMode.OFF, stringResource(R.string.sound_off), "soundOff"),
                ThumbnailOption(SoundMode.VIEWED_APPS, stringResource(R.string.sound_viewed_apps), "soundViewedApps"),
                ThumbnailOption(SoundMode.ENTIRE_COMPUTER, stringResource(R.string.sound_entire), "soundEntireMachine")),
                selected = sound, onSelect = { choice -> model.updateSettings { it.copy(sound = choice) } }, tagPrefix = "Sound")
        }
        SettingsGroup(footer = stringResource(R.string.share_clipboard_footer)) {
            SwitchRow(stringResource(R.string.share_clipboard), settings.sharesClipboard) { on ->
                model.updateSettings { it.copy(sharesClipboard = on) }
            }
        }
        SettingsGroup(footer = stringResource(R.string.transfer_files_footer)) {
            SwitchRow(stringResource(R.string.transfer_files), settings.transfersFiles) { on ->
                model.updateSettings { it.copy(transfersFiles = on) }
            }
        }
        SettingsGroup(footer = stringResource(R.string.remote_notifications_footer)) {
            SwitchRow(stringResource(R.string.remote_notifications), settings.showsRemoteNotifications) { on ->
                model.setShowsRemoteNotifications(on)
            }
        }
        SettingsGroup(footer = stringResource(R.string.close_button_footer)) {
            ThumbnailChoices(title = stringResource(R.string.close_button), options = listOf(
                ThumbnailOption(false, stringResource(R.string.menu_stop_viewing), "closeStopViewing"),
                ThumbnailOption(true, stringResource(R.string.menu_close_remote), "closeOnRemote")),
                selected = settings.closesRemoteWindow, onSelect = { choice -> model.updateSettings { it.copy(closesRemoteWindow = choice) } },
                tagPrefix = "CloseButton")
        }
        SettingsGroup(footer = stringResource(R.string.video_quality_footer)) {
            ThumbnailChoices(title = stringResource(R.string.video_quality), options = listOf(
                ThumbnailOption(uniffi.dm_android.VideoQuality.SMOOTHNESS, stringResource(R.string.quality_standard), "qualityStandard"),
                ThumbnailOption(uniffi.dm_android.VideoQuality.SHARPNESS, stringResource(R.string.quality_high), "qualityHigh"),
                ThumbnailOption(uniffi.dm_android.VideoQuality.LOW_QUALITY, stringResource(R.string.quality_low), "qualityLow")),
                selected = settings.videoQuality, onSelect = { choice -> model.updateSettings { it.copy(videoQuality = choice) } },
                tagPrefix = "VideoQuality")
        }
        // The tutorial and the hints (A-53), as the iPad's General page ends.
        SettingsGroup(footer = stringResource(R.string.onboarding_hints_footer)) {
            SwitchRow(stringResource(R.string.onboarding_show_at_launch), settings.showsWelcomeOnLaunch) { on ->
                model.updateSettings { it.copy(showsWelcomeOnLaunch = on) }
            }
            RowDivider()
            SettingsButtonRow(stringResource(R.string.onboarding_show_tutorial), tag = "ShowTutorial") { model.showWelcome() }
            RowDivider()
            SettingsButtonRow(stringResource(R.string.onboarding_reset_hints), tag = "ShowHintsAgain", isEnabled = model.hasSeenHints) {
                model.resetHints()
            }
        }
    }
}

/** A row that does something at once (a form's `Button`): its title in the brand's color, dimmed while it cannot. */
@Composable
private fun SettingsButtonRow(label: String, tag: String, isEnabled: Boolean = true, onClick: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .clickable(enabled = isEnabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 16.dp)
            .testTag(tag),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodyLarge,
            color = if (isEnabled) MaterialTheme.brand.brand else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.38f),
        )
    }
}

@Composable
private fun KeyboardPage(model: ClientViewModel, layout: KeyLayout, onOpenKeyRemap: () -> Unit) {
    val settings = model.settings ?: return
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        // The starting value of each window; the stage's menu changes it for one window (A-43).
        SettingsGroup(header = stringResource(R.string.settings_input), footer = stringResource(R.string.local_input_method_footer)) {
            SwitchRow(stringResource(R.string.local_input_method_title), settings.usesLocalInputMethod) { on ->
                model.updateSettings { it.copy(usesLocalInputMethod = on) }
            }
        }
        SettingsGroup(header = stringResource(R.string.settings_keyboard)) {
            // Thumbnails of the four layouts (graphical settings): the choices are the same as the menu's.
            Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(stringResource(R.string.keyboard_layout_title), style = MaterialTheme.typography.bodyLarge)
                KeyboardLayoutChoices(
                    selected = layout,
                    onSelect = { choice -> model.updateSettings { it.copy(keyboardLayout = choice) } },
                )
            }
        }
        // The keyboards "Identify Keyboard" can be asked about (A-47). The iPad cannot tell keyboards apart, so it has one row and
        // a button; here each attached keyboard has its own.
        SettingsGroup(header = stringResource(R.string.connected_keyboard), footer = stringResource(R.string.keyboard_layout_footer)) {
            if (model.attachedKeyboards.isEmpty()) {
                Text(
                    stringResource(R.string.no_keyboard_connected),
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 16.dp, vertical = 14.dp),
                )
            } else {
                model.attachedKeyboards.forEachIndexed { index, keyboard ->
                    if (index > 0) HorizontalDivider()
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 52.dp)
                            .clickable(role = Role.Button) { model.identifyKeyboard(keyboard.descriptor) }
                            .padding(horizontal = 16.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(keyboard.name, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                        Text(
                            identificationText(keyboard.result),
                            style = MaterialTheme.typography.bodyLarge,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        // What was found, or that it was skipped, can be forgotten (G-98); tapping the row asks again.
                        if (keyboard.result != null) {
                            // Destructive, as the iPad's (`.destructive`) and the server list's "Forget Server" here.
                            TextButton(onClick = { model.forgetKeyboardIdentification(keyboard.descriptor) }) {
                                Text(stringResource(R.string.keyboard_identify_forget), color = MaterialTheme.colorScheme.error)
                            }
                        }
                    }
                }
            }
        }
        // Key mapping and the right ⌘ are the "Keys" group on every client (G-66). The right ⌘ takes effect at the next
        // connection (the hello says it); a mapping at once.
        SettingsGroup(header = stringResource(R.string.settings_keys), footer = stringResource(R.string.right_command_footer)) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 52.dp)
                    .clickable(role = Role.Button, onClick = onOpenKeyRemap)
                    .padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(stringResource(R.string.settings_key_remap), style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            RowDivider()
            SwitchRow(stringResource(R.string.right_command_title), settings.rightCommandIsWindowsKey) { on ->
                model.updateSettings { it.copy(rightCommandIsWindowsKey = on) }
            }
            CommandKeysFigure(settings.rightCommandIsWindowsKey)
        }
    }
}

/** The statistics overlay on its own page (the Display page had them first and they stood out): whether it is shown, how much it shows, where it sits and the diagnostics. */
@Composable
private fun StatisticsPage(model: ClientViewModel) {
    val settings = model.settings ?: return
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        SettingsGroup(footer = stringResource(R.string.statistics_footer)) {
            SwitchRow(stringResource(R.string.show_statistics), settings.showsStatistics) { on ->
                model.updateSettings { it.copy(showsStatistics = on) }
            }
            RowDivider()
            ThumbnailChoices(title = stringResource(R.string.statistics_style), options = listOf(
                ThumbnailOption(false, stringResource(R.string.statistics_compact), "statisticsCompact"),
                ThumbnailOption(true, stringResource(R.string.statistics_detailed), "statisticsDetailed")),
                selected = settings.detailedStatistics, onSelect = { choice -> model.updateSettings { it.copy(detailedStatistics = choice) } },
                tagPrefix = "StatisticsStyle")
            RowDivider()
            SwitchRow(stringResource(R.string.show_diagnostics), settings.showsDiagnostics) { on -> model.updateSettings { it.copy(showsDiagnostics = on) } }
            RowDivider()
            ThumbnailChoices(
                title = stringResource(R.string.statistics_position),
                options = listOf(
                    ThumbnailOption(StatisticsCorner.TOP_LEADING, stringResource(R.string.corner_top_left), "cornerTopLeading"),
                    ThumbnailOption(StatisticsCorner.TOP_TRAILING, stringResource(R.string.corner_top_right), "cornerTopTrailing"),
                    ThumbnailOption(StatisticsCorner.BOTTOM_LEADING, stringResource(R.string.corner_bottom_left), "cornerBottomLeading"),
                    ThumbnailOption(StatisticsCorner.BOTTOM_TRAILING, stringResource(R.string.corner_bottom_right), "cornerBottomTrailing"),
                ),
                selected = settings.statisticsCorner,
                onSelect = { corner -> model.updateSettings { it.copy(statisticsCorner = corner) } },
                tagPrefix = "StatisticsCorner",
            )
        }
    }
}

@Composable
private fun DisplayPage(model: ClientViewModel) {
    val settings = model.settings ?: return
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        SettingsGroup(footer = stringResource(R.string.window_size_footer)) {
            ThumbnailChoices(
                title = stringResource(R.string.window_size_title),
                options = listOf(
                    ThumbnailOption(false, stringResource(R.string.window_size_fit), "windowSizeFit"),
                    ThumbnailOption(true, stringResource(R.string.window_size_keep), "windowSizeKeep"),
                ),
                selected = settings.keepsWindowSize,
                onSelect = { keeps -> model.setWindowSizeMode(keeps) },
                tagPrefix = "WindowSize",
            )
        }
        if (model.canUsePictureInPicture) {
            SettingsGroup(header = stringResource(R.string.picture_in_picture), footer = stringResource(R.string.picture_in_picture_footer)) {
                SwitchRow(stringResource(R.string.picture_in_picture_on_leave), settings.startsPictureInPictureOnLeave) { on ->
                    model.updateSettings { it.copy(startsPictureInPictureOnLeave = on) }
                }
            }
        }
    }
}

/** Touch input and the on-screen keys (the iPad's Touch page): the default touch mode, edge scrolling, the long press time and the key palette. */
@Composable
private fun TouchPage(model: ClientViewModel, onOpenPalette: () -> Unit) {
    val settings = model.settings ?: return
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        SettingsGroup(footer = stringResource(R.string.touch_footer)) {
            ThumbnailChoices(
                title = stringResource(R.string.default_touch_title),
                options = listOf(
                    ThumbnailOption(TouchMode.Touch, stringResource(R.string.touch_touch), "touchDirect"),
                    ThumbnailOption(TouchMode.Trackpad, stringResource(R.string.touch_trackpad), "touchTrackpad"),
                ),
                selected = if (settings.touchIsTrackpad) TouchMode.Trackpad else TouchMode.Touch,
                onSelect = { mode -> model.chooseTouchMode(mode) },
                tagPrefix = "DefaultTouch",
            )
            RowDivider()
            SwitchRow(stringResource(R.string.edge_scroll_title), settings.trackpadEdgeScroll) { on ->
                model.updateSettings { it.copy(trackpadEdgeScroll = on) }
            }
            // What it does: the cursor in a band along the edge scrolls the window.
            SettingsPictureRow("edgeScroll", isDimmed = !settings.trackpadEdgeScroll)
        }
        SettingsGroup(footer = stringResource(R.string.long_press_footer)) {
            LongPressTimeRow(settings.longPressDuration) { seconds ->
                model.updateSettings { it.copy(longPressDuration = seconds) }
            }
        }
        // Only a screen with room for the two halves of the stage draws that keyboard (A-75).
        if (LocalConfiguration.current.smallestScreenWidthDp >= 600) {
            SettingsGroup(header = stringResource(R.string.on_screen_keyboard), footer = stringResource(R.string.on_screen_keyboard_footer)) {
                PickerRow(
                    title = stringResource(R.string.keyboard_layout_title),
                    options = screenKeyboardLayouts(),
                    selected = settings.screenKeyboardLayout,
                    onSelect = { layout -> model.updateSettings { it.copy(screenKeyboardLayout = layout) } },
                )
                RowDivider()
                PickerRow(
                    title = stringResource(R.string.key_arrangement),
                    options = SCREEN_KEYBOARD_STYLES,
                    selected = settings.screenKeyboardStyle,
                    onSelect = { style -> model.updateSettings { it.copy(screenKeyboardStyle = style) } },
                )
            }
        }
        SettingsGroup(footer = stringResource(R.string.key_palette_footer)) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 52.dp)
                    .clickable(role = Role.Button, onClick = onOpenPalette)
                    .padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(stringResource(R.string.settings_key_palette), style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun ServersPage(model: ClientViewModel) {
    SettingsGroup(footer = stringResource(R.string.settings_servers_footer)) {
        if (model.savedServers.isEmpty()) {
            Text(
                stringResource(R.string.settings_no_servers),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 14.dp),
            )
        }
        model.savedServers.forEachIndexed { index, server ->
            if (index > 0) RowDivider()
            Row(
                modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                ServerIcon(server.platform, size = 32.dp)
                Column(modifier = Modifier.weight(1f)) {
                    Text(server.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    val last = if (server.lastConnected > 0u) {
                        " · " + DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(server.lastConnected.toLong() * 1000))
                    } else {
                        ""
                    }
                    Text(
                        "${server.host}:${server.port}$last",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        // Two lines at most (the date follows the address and wraps as on the iPad).
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                TextButton(onClick = { model.forgetServer(server.id) }) {
                    Text(stringResource(R.string.forget_server), color = MaterialTheme.colorScheme.error)
                }
            }
        }
    }
}

private enum class SystemInfoTone { Neutral, Success, Warning, Danger }

private data class SystemInfoRow(val label: String, val value: String, val tone: SystemInfoTone = SystemInfoTone.Neutral)

private sealed interface AndroidDecoderInfo {
    data class Hardware(val name: String, val maxInstances: Int) : AndroidDecoderInfo
    data class Software(val name: String, val maxInstances: Int) : AndroidDecoderInfo
    data object Unavailable : AndroidDecoderInfo
}

private data class AndroidSystemProbe(
    val osText: String,
    val hevc: AndroidDecoderInfo,
    val h264: AndroidDecoderInfo,
    val maxVideoSize: Pair<Int, Int>?,
    val maxConcurrentDecoders: Int?,
) {
    companion object {
        fun read(): AndroidSystemProbe {
            val abi = Build.SUPPORTED_ABIS.firstOrNull()?.takeIf { it.isNotBlank() } ?: "?"
            val osText = "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT}) · $abi"
            val infos = runCatching { MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.toList() }.getOrNull().orEmpty()
            val hevc = findDecoder(infos, "video/hevc")
            val h264 = findDecoder(infos, "video/avc")
            val instances = listOfNotNull(
                (hevc as? AndroidDecoderInfo.Hardware)?.maxInstances ?: (hevc as? AndroidDecoderInfo.Software)?.maxInstances,
                (h264 as? AndroidDecoderInfo.Hardware)?.maxInstances ?: (h264 as? AndroidDecoderInfo.Software)?.maxInstances,
            ).filter { it > 0 }.minOrNull()
            return AndroidSystemProbe(
                osText = osText,
                hevc = hevc,
                h264 = h264,
                maxVideoSize = runCatching { ClientViewModel.decoderSizeLimit() }.getOrNull(),
                maxConcurrentDecoders = instances,
            )
        }

        private fun findDecoder(infos: List<android.media.MediaCodecInfo>, mime: String): AndroidDecoderInfo {
            val info = infos.firstOrNull { codec ->
                !codec.isEncoder && !codec.name.endsWith(".secure") &&
                    codec.supportedTypes.any { it.equals(mime, ignoreCase = true) }
            } ?: return AndroidDecoderInfo.Unavailable
            val maxInstances = runCatching { info.getCapabilitiesForType(mime).maxSupportedInstances }.getOrDefault(0)
            val isHardware = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                info.isHardwareAccelerated && !info.isSoftwareOnly
            } else {
                !info.name.startsWith("OMX.google.", ignoreCase = true) && !info.name.startsWith("c2.android.", ignoreCase = true)
            }
            return if (isHardware) {
                AndroidDecoderInfo.Hardware(info.name, maxInstances)
            } else {
                AndroidDecoderInfo.Software(info.name, maxInstances)
            }
        }
    }
}

internal fun formatSystemInfoText(header: String, rows: List<Pair<String, String>>): String =
    (listOf(header) + rows.map { (label, value) -> "$label: $value" }).joinToString("\n")

@Composable
private fun AboutPage() {
    val context = LocalContext.current
    val appVersion = remember(context) {
        runCatching {
            @Suppress("DEPRECATION")
            context.packageManager.getPackageInfo(context.packageName, 0).versionName
        }.getOrNull()?.takeIf { it.isNotBlank() } ?: "0.9.4"
    }
    val protocol = remember { protocolVersion().toInt() }
    val probe = remember { AndroidSystemProbe.read() }

    val decodeRow: @Composable (String, AndroidDecoderInfo) -> SystemInfoRow = { label, info ->
        when (info) {
            is AndroidDecoderInfo.Hardware -> {
                val value = if (info.name.isNotBlank()) stringResource(R.string.sysinfo_hardware_named, info.name) else stringResource(R.string.sysinfo_hardware)
                SystemInfoRow(label, value, SystemInfoTone.Success)
            }
            is AndroidDecoderInfo.Software -> {
                val value = if (info.name.isNotBlank()) stringResource(R.string.sysinfo_software_named, info.name) else stringResource(R.string.sysinfo_software)
                SystemInfoRow(label, value, SystemInfoTone.Warning)
            }
            AndroidDecoderInfo.Unavailable -> SystemInfoRow(label, stringResource(R.string.sysinfo_unavailable), SystemInfoTone.Danger)
        }
    }

    val rows = buildList {
        add(SystemInfoRow(stringResource(R.string.sysinfo_os), probe.osText))
        add(decodeRow(stringResource(R.string.sysinfo_hevc_decode), probe.hevc))
        add(decodeRow(stringResource(R.string.sysinfo_h264_decode), probe.h264))
        probe.maxVideoSize?.let { (width, height) ->
            add(SystemInfoRow(stringResource(R.string.sysinfo_max_video_resolution), "$width × $height"))
        }
        probe.maxConcurrentDecoders?.let { maxInstances ->
            add(SystemInfoRow(stringResource(R.string.sysinfo_max_concurrent_decoders), maxInstances.toString()))
        }
    }

    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(copied) {
        if (copied) {
            delay(1500)
            copied = false
        }
    }

    Column(
        modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        AppIcon(size = 64.dp)
        Text(stringResource(R.string.app_name), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
        Text(
            stringResource(R.string.about_version, appVersion, protocol),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            stringResource(R.string.about_tagline),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
            modifier = Modifier.padding(horizontal = 24.dp),
        )
        Column(
            modifier = Modifier.fillMaxWidth().padding(top = 12.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    stringResource(R.string.system_information),
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                IconButton(
                    onClick = {
                        val header = "DeskMelt $appVersion (Protocol $protocol)"
                        val plain = formatSystemInfoText(header, rows.map { it.label to it.value })
                        val clipboard = context.getSystemService(ClipboardManager::class.java)
                        clipboard?.setPrimaryClip(ClipData.newPlainText(header, plain))
                        copied = true
                    },
                    modifier = Modifier.size(32.dp),
                ) {
                    Icon(
                        imageVector = if (copied) Icons.Filled.Check else Icons.Filled.ContentCopy,
                        contentDescription = stringResource(if (copied) R.string.copied else R.string.copy_system_information),
                        tint = if (copied) MaterialTheme.brand.success else MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.size(18.dp),
                    )
                }
            }
            DeskMeltCard(modifier = Modifier.fillMaxWidth(), contentPadding = 0.dp) {
                rows.forEachIndexed { index, row ->
                    if (index > 0) RowDivider()
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Text(
                            row.label,
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurface,
                            modifier = Modifier.weight(1f),
                        )
                        Text(
                            row.value,
                            style = MaterialTheme.typography.bodyMedium,
                            color = when (row.tone) {
                                SystemInfoTone.Neutral -> MaterialTheme.colorScheme.onSurfaceVariant
                                SystemInfoTone.Success -> MaterialTheme.brand.success
                                SystemInfoTone.Warning -> MaterialTheme.brand.warning
                                SystemInfoTone.Danger -> MaterialTheme.brand.danger
                            },
                            textAlign = TextAlign.End,
                            modifier = Modifier.weight(1.2f),
                        )
                    }
                }
            }
        }
        PrivacyPolicyLink()
    }
}

/** Google Play requires a link to the privacy policy inside the app (A-74), as the App Store does for the iPad's page. */
@Composable
private fun PrivacyPolicyLink() {
    val uriHandler = LocalUriHandler.current
    val url = stringResource(R.string.privacy_policy_url)
    DeskMeltCard(modifier = Modifier.fillMaxWidth(), contentPadding = 0.dp) {
        Text(
            stringResource(R.string.privacy_policy),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.brand.brand,
            modifier = Modifier
                .fillMaxWidth()
                // A device without a browser refuses the address.
                .clickable(role = Role.Button) { runCatching { uriHandler.openUri(url) } }
                .padding(horizontal = 16.dp, vertical = 14.dp),
        )
    }
}

/** A group of rows in a card, under a small title and above an optional note (a grouped form's section). */
@Composable
internal fun SettingsGroup(header: String? = null, footer: String? = null, content: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (header != null) {
            Text(
                header,
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 4.dp),
            )
        }
        DeskMeltCard(modifier = Modifier.fillMaxWidth(), contentPadding = 0.dp) { content() }
        if (footer != null) {
            Text(
                footer,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 4.dp),
            )
        }
    }
}

@Composable
internal fun RowDivider() = HorizontalDivider(color = MaterialTheme.brand.cardBorder, modifier = Modifier.padding(start = 16.dp))

/** What the long press slider offers, in seconds (the iPad's `ClientSettings.longPressDurationRange`). */
private val LONG_PRESS_SECONDS = 0.3f..1.2f

/**
 * The long press time: a slider in tenths of a second with the value beside it, as the iPad's. The slider keeps its own
 * value while the finger is on it and saves when it is let go, so the file is not written at every step.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun LongPressTimeRow(seconds: Double, onChange: (Double) -> Unit) {
    var value by remember(seconds) { mutableStateOf(seconds) }
    val title = stringResource(R.string.long_press_title)
    val brand = MaterialTheme.brand.brand
    val colors = SliderDefaults.colors(
        thumbColor = Color.White,
        activeTrackColor = brand,
        inactiveTrackColor = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.16f),
    )
    val interaction = remember { MutableInteractionSource() }
    Row(
        modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(title, style = MaterialTheme.typography.bodyLarge, maxLines = 1, modifier = Modifier.weight(1f))
        // The ring closing over the time that is chosen.
        LongPressRingView(value)
        // A round white thumb on a plain track, as the iPad's slider (not Material's bar and end dot).
        Slider(
            value = value.toFloat(),
            onValueChange = { value = (it * 10).roundToInt() / 10.0 },
            onValueChangeFinished = { onChange(value) },
            valueRange = LONG_PRESS_SECONDS,
            colors = colors,
            interactionSource = interaction,
            // The card is white too, so the thumb has a shadow (the iPad's has one).
            thumb = {
                Box(Modifier.size(28.dp).shadow(3.dp, CircleShape).background(Color.White, CircleShape))
            },
            track = { state -> SliderDefaults.Track(state, colors = colors, thumbTrackGapSize = 0.dp, drawStopIndicator = null) },
            modifier = Modifier.width(112.dp).semantics { contentDescription = title },
        )
        Text(
            stringResource(R.string.long_press_value, value),
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.End,
            modifier = Modifier.width(48.dp),
        )
    }
}

/** A `Picker` in a form: the title, the value chosen in gray, and a menu of the choices with a check by the one in use. */
@Composable
internal fun <T> PickerRow(title: String, options: List<Pair<T, String>>, selected: T, onSelect: (T) -> Unit) {
    var isOpen by remember { mutableStateOf(false) }
    Box {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 52.dp)
                .clickable(role = Role.DropdownList) { isOpen = true }
                .padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(title, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            Text(
                options.firstOrNull { it.first == selected }?.second.orEmpty(),
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                // Measured first, so that the title keeps the rest and the value sits at the end of the row.
                modifier = Modifier.widthIn(max = 200.dp),
            )
            Icon(Icons.Filled.UnfoldMore, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(20.dp))
        }
        DropdownMenu(expanded = isOpen, onDismissRequest = { isOpen = false }) {
            options.forEach { (value, label) ->
                DropdownMenuItem(
                    text = { Text(label) },
                    leadingIcon = { if (value == selected) Icon(Icons.Filled.Check, contentDescription = null) else Box(Modifier.size(24.dp)) },
                    onClick = {
                        isOpen = false
                        onSelect(value)
                    },
                )
            }
        }
    }
}

@Composable
internal fun SwitchRow(label: String, checked: Boolean, isEnabled: Boolean = true, onChange: (Boolean) -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .clickable(enabled = isEnabled, role = Role.Switch) { onChange(!checked) }
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
        // Green when on, as the iPad's switch.
        Switch(
            checked = checked,
            onCheckedChange = onChange,
            enabled = isEnabled,
            colors = SwitchDefaults.colors(
                checkedThumbColor = Color.White,
                checkedTrackColor = MaterialTheme.brand.success,
                checkedBorderColor = MaterialTheme.brand.success,
            ),
        )
    }
}

/** What "Identify Keyboard" found, as the settings show it (null: the keyboard was never asked about). */
@Composable
private fun identificationText(result: KeyboardIdentified?): String = stringResource(
    when (result) {
        KeyboardIdentified.JIS -> R.string.layout_jis
        KeyboardIdentified.ANSI -> R.string.layout_ansi
        KeyboardIdentified.ISO -> R.string.layout_iso
        KeyboardIdentified.SKIPPED -> R.string.keyboard_skipped
        null -> R.string.keyboard_not_identified
    },
)
