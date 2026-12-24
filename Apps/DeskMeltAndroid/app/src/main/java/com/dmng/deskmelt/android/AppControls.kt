package com.dmng.deskmelt.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/**
 * "App Controls…" (A-38; the iPad's sheet): what the app of the window on the stage remembers about how it is controlled,
 * in one place. The same form as Settings › App Settings ([AppControlsContent], G-95). "Manage Presets…" opens the presets
 * inside the sheet, as the iPad's does (S-3); Back returns to the form.
 */
@Composable
fun AppControlsSheet(model: ClientViewModel, onDismiss: () -> Unit) {
    val app = remember { model.stageAppTarget() } ?: return
    val store = model.settingsStore
    // The key palette's pages inside the sheet: null shows the form.
    var paletteRoute by rememberSaveable { mutableStateOf<String?>(null) }
    var paletteRevision by remember { mutableIntStateOf(0) }
    // The stage stays composed under the sheet, so nothing else reads back a preset edited here (as `closeSettingsOverStage`).
    val dismiss = {
        onDismiss()
        model.refreshPalette()
    }
    // One sheet for the form and the palette's pages, so that going between them does not close and open it again; Back
    // inside the sheet's own window returns to the parent page (review of 88e8c73..c31532d, R12).
    AdaptiveSheet(dismiss) {
        val route = paletteRoute
        if (route != null && store != null) {
            BackHandler { paletteRoute = PaletteRoute.parent(route) }
            Column(modifier = Modifier.navigationBarsPadding().verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 16.dp)) {
                Row(modifier = Modifier.fillMaxWidth().padding(top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    IconButton(onClick = { paletteRoute = PaletteRoute.parent(route) }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = stringResource(R.string.menu_back))
                    }
                    Text(
                        paletteRouteTitle(store, route, paletteRevision),
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(onClick = dismiss) { Text(stringResource(R.string.settings_close)) }
                }
                KeyPaletteSettings(
                    store,
                    route,
                    paletteRevision,
                    onChanged = {
                        paletteRevision += 1
                        model.refreshPalette()
                    },
                    onRoute = { paletteRoute = it },
                )
            }
        } else {
            Column(
                modifier = Modifier.navigationBarsPadding().verticalScroll(rememberScrollState()).padding(bottom = 16.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                // The title and Done, as the iPad's sheet (its toolbar's confirmation action) and the gesture list here (A-56).
                Row(modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        app.name.ifEmpty { stringResource(R.string.app_controls) },
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(onClick = dismiss) { Text(stringResource(R.string.settings_close)) }
                }
                AppControlsContent(model, app, onManage = { paletteRoute = PaletteRoute.LIST })
            }
        }
    }
}

/**
 * Everything one remote app remembers (G-95; the iPad's `AppControlsForm`): its touch mode, its key preset and whether its
 * bar floats, and its game controller (whether the pad goes to the server as a controller, the profile of keys, the
 * on-screen pad). For the stage's app the choices act at once; for another they are only remembered, and "Send as Game
 * Controller" is used the next time the app is on the stage.
 */
@Composable
fun AppControlsContent(model: ClientViewModel, app: AppTarget, onManage: () -> Unit) {
    // Read when the form opens, so that a preset made in the editor is there.
    val presets = remember { model.palettePresets() }
    val profiles = remember { model.gamepadProfiles() }
    // Raised by every change: the values below are read from the store again.
    var revision by remember { mutableIntStateOf(0) }
    val isStage = model.isStageApp(app)
    val touch = remember(revision, app) { model.appTouchMode(app) }
    val presetId = remember(revision, app) { model.appPresetId(app) }
    val isFloating = remember(revision, app) { model.appIsFloating(app) }
    val profileId = remember(revision, app) { model.appGamepadProfileId(app) }
    val showsPad = remember(revision, app) { model.appShowsVirtualGamepad(app) }
    val canSendAsController = !isStage || model.hasVirtualGamepad()
    val sendsAsController = canSendAsController && remember(revision, app) { model.appSendsController(app) }
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
        SettingsGroup(header = stringResource(R.string.settings_touch)) {
            val defaultName = stringResource(if (model.defaultTouchMode == TouchMode.Trackpad) R.string.touch_trackpad else R.string.touch_touch)
            PickerRow(
                title = stringResource(R.string.touch_button),
                options = listOf<Pair<TouchMode?, String>>(
                    TouchMode.Touch to stringResource(R.string.touch_touch),
                    TouchMode.Trackpad to stringResource(R.string.touch_trackpad),
                    null to stringResource(R.string.touch_use_default, defaultName),
                ),
                selected = touch,
                onSelect = { model.setAppTouchMode(app, it); revision += 1 },
            )
        }
        SettingsGroup(header = stringResource(R.string.settings_key_palette)) {
            PickerRow(
                title = stringResource(R.string.palette_key_presets),
                options = presets.map { it.id to presetDisplayName(it.name, it.isBuiltIn) },
                selected = presetId,
                onSelect = { model.setAppPreset(app, it); revision += 1 },
            )
            RowDivider()
            SwitchRow(stringResource(R.string.palette_float), isFloating) { on -> model.setAppFloating(app, on); revision += 1 }
        }
        SettingsGroup(
            header = stringResource(R.string.gamepad_menu_title),
            footer = if (isStage) null else stringResource(R.string.app_controls_send_later_footer),
        ) {
            // Only a server with a virtual controller can take the pad as one.
            SwitchRow(stringResource(R.string.gamepad_send_as_controller), sendsAsController, isEnabled = canSendAsController) { on ->
                model.setAppSendsController(app, on)
                revision += 1
            }
            // What the pad becomes: keys, or a game controller on the server.
            SettingsPictureRow(if (sendsAsController) "sendAsController" else "sendAsKeys")
            RowDivider()
            PickerRow(
                title = stringResource(R.string.palette_gamepad_header),
                options = profiles.map { it.id to gamepadProfileDisplayName(it.name, it.isBuiltIn) },
                selected = profileId,
                onSelect = { model.setAppGamepadProfile(app, it); revision += 1 },
            )
            RowDivider()
            SwitchRow(stringResource(R.string.show_virtual_gamepad), showsPad) { on -> model.setAppShowsVirtualGamepad(app, on); revision += 1 }
        }
        SettingsGroup(footer = stringResource(R.string.presets_shared_footer)) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 52.dp)
                    .clickable(role = Role.Button, onClick = onManage)
                    .padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Icon(Icons.Filled.Tune, contentDescription = null)
                Text(stringResource(R.string.palette_manage), style = MaterialTheme.typography.bodyLarge)
            }
        }
    }
}
