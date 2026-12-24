package com.dmng.deskmelt.android

import androidx.compose.ui.platform.LocalContext
import androidx.compose.runtime.DisposableEffect
import android.view.InputDevice
import android.hardware.input.InputManager
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.ArrowDownward
import androidx.compose.material.icons.filled.ArrowUpward
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.dm_android.PaletteKeyInfo
import uniffi.dm_android.PaletteKeyKind
import uniffi.dm_android.PaletteKeyOption
import uniffi.dm_android.PaletteKeySpec
import uniffi.dm_android.PalettePresetInfo
import uniffi.dm_android.SettingsStore
import uniffi.dm_android.palettePickerKind

/**
 * The key palette's editor (A-18b), inside Settings › Touch, as the iPad's `KeyPaletteSettingsView`: the presets (the
 * built-in ones, which can be duplicated, and the user's, which can be renamed, rearranged, added to and deleted). The game
 * controller profiles and what each app remembers have pages of their own (G-95: [GameControllerPage], [AppSettingsPage]),
 * which use the same routes for the profile editor. A route is a string so that it survives a rotation: [PaletteRoute].
 */
internal object PaletteRoute {
    const val LIST = "list"
    fun preset(id: String) = "preset:$id"
    fun add(id: String) = "add:$id"
    fun edit(id: String, index: Int) = "edit:$id:$index"
    fun profile(id: String) = "profile:$id"
    fun bind(profileId: String, controlId: String) = "bind:$profileId:$controlId"

    /** The part of a route after its kind (`preset:<id>` gives the id); null for the list. */
    private fun parts(route: String): List<String> = route.split(':').drop(1)

    /** The id of the preset or profile a route is about; null for the list. */
    fun presetId(route: String): String? = parts(route).firstOrNull()?.ifEmpty { null }

    /** The control a `bind:` route sets. */
    fun controlId(route: String): String? = parts(route).getOrNull(1)

    /** The place of the key an `edit:` route changes. */
    fun keyIndex(route: String): Int? = parts(route).getOrNull(1)?.toIntOrNull()?.takeIf { it >= 0 }

    /** Where Back goes from a route; null leaves the palette. */
    fun parent(route: String): String? = when {
        route.startsWith("add:") -> preset(route.removePrefix("add:"))
        route.startsWith("edit:") -> presetId(route)?.let { preset(it) }
        route.startsWith("bind:") -> presetId(route)?.let { profile(it) }
        route.startsWith("preset:") || route.startsWith("profile:") -> LIST
        else -> null
    }
}

/** The standard preset's id (`KeyPalettePreset::STANDARD_ID`), which "New Preset" copies. */
private const val STANDARD_PRESET_ID = "6d9c8a1e-0000-4000-8000-000000000001"

/** The default game controller profile's id (`GamepadProfile::ARROW_KEYS_ID`), which "New Profile" copies. */
private const val ARROW_KEYS_PROFILE_ID = "6d9c8a1e-0000-4000-8000-000000000101"

/** A built-in preset's name in the app's language; the user's own are shown as typed. */
@Composable
internal fun presetDisplayName(name: String, isBuiltIn: Boolean): String {
    if (!isBuiltIn) return name
    return when (name) {
        "Standard" -> stringResource(R.string.preset_standard)
        "Terminal" -> stringResource(R.string.preset_terminal)
        "Novel Game" -> stringResource(R.string.preset_novel_game)
        "Code Editor" -> stringResource(R.string.preset_code_editor)
        else -> name
    }
}

/** A part of a key's name (`Control`, `Left Arrow`, `Scroll Up`) in the app's language; the rest read the same. */
@Composable
private fun partName(part: String): String = when (part) {
    "Forward Delete" -> stringResource(R.string.key_forward_delete)
    "Space" -> stringResource(R.string.key_space)
    "Left Arrow" -> stringResource(R.string.key_left_arrow)
    "Right Arrow" -> stringResource(R.string.key_right_arrow)
    "Up Arrow" -> stringResource(R.string.key_up_arrow)
    "Down Arrow" -> stringResource(R.string.key_down_arrow)
    "Click" -> stringResource(R.string.mouse_click)
    "Right Click" -> stringResource(R.string.mouse_right_click)
    "Middle Click" -> stringResource(R.string.mouse_middle_click)
    "Scroll Up" -> stringResource(R.string.mouse_scroll_up)
    "Scroll Down" -> stringResource(R.string.mouse_scroll_down)
    "Scroll Left" -> stringResource(R.string.mouse_scroll_left)
    "Scroll Right" -> stringResource(R.string.mouse_scroll_right)
    else -> part
}

/** A game controller profile's name: the built-in ones in the app's language, the user's as typed. */
@Composable
internal fun gamepadProfileDisplayName(name: String, isBuiltIn: Boolean): String {
    if (!isBuiltIn) return name
    return when (name) {
        "Arrow Keys and Z/X" -> stringResource(R.string.gamepad_arrow_keys)
        "WASD" -> stringResource(R.string.gamepad_wasd)
        "Novel Game" -> stringResource(R.string.preset_novel_game)
        else -> name
    }
}

/** A control of the pad (`D-pad Up`, `Left Shoulder`) in the app's language. */
@Composable
private fun controlName(name: String): String {
    val id = when (name) {
        "A" -> R.string.pad_control_a
        "B" -> R.string.pad_control_b
        "X" -> R.string.pad_control_x
        "Y" -> R.string.pad_control_y
        "Left Shoulder" -> R.string.pad_control_left_shoulder
        "Right Shoulder" -> R.string.pad_control_right_shoulder
        "Left Trigger" -> R.string.pad_control_left_trigger
        "Right Trigger" -> R.string.pad_control_right_trigger
        "View" -> R.string.pad_control_view
        "Menu" -> R.string.pad_control_menu
        "Left Stick Press" -> R.string.pad_control_left_stick_press
        "Right Stick Press" -> R.string.pad_control_right_stick_press
        "D-pad Up" -> R.string.pad_control_d_pad_up
        "D-pad Down" -> R.string.pad_control_d_pad_down
        "D-pad Left" -> R.string.pad_control_d_pad_left
        "D-pad Right" -> R.string.pad_control_d_pad_right
        "Left Stick Up" -> R.string.pad_control_left_stick_up
        "Left Stick Down" -> R.string.pad_control_left_stick_down
        "Left Stick Left" -> R.string.pad_control_left_stick_left
        "Left Stick Right" -> R.string.pad_control_left_stick_right
        "Right Stick Up" -> R.string.pad_control_right_stick_up
        "Right Stick Down" -> R.string.pad_control_right_stick_down
        "Right Stick Left" -> R.string.pad_control_right_stick_left
        "Right Stick Right" -> R.string.pad_control_right_stick_right
        else -> return name
    }
    return stringResource(id)
}

/** What a key is called in a list: its title, else its parts. */
@Composable
private fun keyLabel(key: PaletteKeyInfo): String {
    val parts = key.spokenParts.map { partName(it) }
    return key.title ?: parts.joinToString(" ")
}

/** The title of the screen a route shows; [revision] makes it read the store again after a change. */
@Composable
internal fun paletteRouteTitle(store: SettingsStore, route: String, revision: Int): String {
    val id = PaletteRoute.presetId(route)
    return when {
        route.startsWith("add:") -> stringResource(R.string.palette_add_key)
        route.startsWith("edit:") -> stringResource(R.string.palette_edit_key)
        route.startsWith("bind:") && id != null -> {
            val control = remember(revision, route) { store.paletteGamepadControls(id).firstOrNull { it.id == PaletteRoute.controlId(route) } }
            control?.let { controlName(it.name) }.orEmpty()
        }
        route.startsWith("profile:") && id != null -> remember(revision, id) { store.paletteGamepadProfiles().firstOrNull { it.id == id } }
            ?.let { gamepadProfileDisplayName(it.name, it.isBuiltIn) }.orEmpty()
        id != null -> remember(revision, id) { store.palettePresets().firstOrNull { it.id == id } }
            ?.let { presetDisplayName(it.name, it.isBuiltIn) }.orEmpty()
        else -> stringResource(R.string.settings_key_palette)
    }
}

/**
 * The page of a route. [onRoute] moves to another route; null leaves the palette. Every change calls [onChanged], which
 * raises [revision], so that what the page and its title read from the store is read again.
 */
@Composable
internal fun KeyPaletteSettings(store: SettingsStore, route: String, revision: Int, onChanged: () -> Unit, onRoute: (String?) -> Unit) {
    val changed = onChanged
    val id = PaletteRoute.presetId(route)
    when {
        // Keyed by the route, so that the picker's saved state never carries over to another key or control.
        route.startsWith("add:") && id != null -> key(route) {
            KeyPickerPage(store) { spec ->
                store.paletteAddKey(id, spec)
                changed()
                onRoute(PaletteRoute.preset(id))
            }
        }
        route.startsWith("edit:") && id != null -> {
            val index = PaletteRoute.keyIndex(route)
            if (index != null) {
                // Opens on the key in that place.
                val initial = remember(revision, route) { store.palettePresetKeys(id).getOrNull(index)?.spec }
                key(route) {
                    KeyPickerPage(store, initial) { spec ->
                        store.paletteReplaceKey(id, index.toUInt(), spec)
                        changed()
                        onRoute(PaletteRoute.preset(id))
                    }
                }
            }
        }
        route.startsWith("bind:") && id != null -> {
            val controlId = PaletteRoute.controlId(route)
            if (controlId != null) {
                // Opens on the key the control has.
                val initial = remember(revision, route) { store.paletteGamepadControls(id).firstOrNull { it.id == controlId }?.binding?.spec }
                key(route) {
                    KeyPickerPage(store, initial) { spec ->
                        store.paletteBindGamepadControl(id, controlId, spec)
                        changed()
                        onRoute(PaletteRoute.profile(id))
                    }
                }
            }
        }
        route.startsWith("profile:") && id != null -> ProfileEditorPage(store, id, revision, onRoute, changed)
        route.startsWith("preset:") && id != null -> PresetEditorPage(store, id, revision, onRoute, changed)
        else -> PresetListPage(store, revision, onRoute, changed)
    }
}

@Composable
private fun PresetListPage(store: SettingsStore, revision: Int, onRoute: (String?) -> Unit, onChanged: () -> Unit) {
    val presets = remember(revision) { store.palettePresets() }
    val newPresetName = stringResource(R.string.palette_new_preset)
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        SettingsGroup(header = stringResource(R.string.palette_presets_header), footer = stringResource(R.string.palette_builtin_footer)) {
            presets.forEach { preset ->
                PresetRow(preset, onClick = { onRoute(PaletteRoute.preset(preset.id)) })
                RowDivider()
            }
            ActionRow(Icons.Filled.Add, stringResource(R.string.palette_new_preset)) {
                store.paletteDuplicate(STANDARD_PRESET_ID, newPresetName)
                onChanged()
            }
        }
        Text(
            stringResource(R.string.palette_shortcut_footer),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 4.dp),
        )
    }
}

/** Settings › Game Controller (G-95; the iPad's `GameControllerSettings`): the connected controllers and the profiles. */
@Composable
internal fun GameControllerPage(store: SettingsStore, revision: Int, onRoute: (String?) -> Unit, onChanged: () -> Unit) {
    val profiles = remember(revision) { store.paletteGamepadProfiles() }
    val newProfileName = stringResource(R.string.palette_new_profile)
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        ConnectedControllersGroup()
        SettingsGroup(header = stringResource(R.string.gamepad_profiles_header), footer = stringResource(R.string.palette_profiles_footer)) {
            profiles.forEach { profile ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 52.dp)
                        .clickable(role = Role.Button) { onRoute(PaletteRoute.profile(profile.id)) }
                        .padding(horizontal = 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        gamepadProfileDisplayName(profile.name, profile.isBuiltIn),
                        style = MaterialTheme.typography.bodyLarge,
                        modifier = Modifier.weight(1f),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                RowDivider()
            }
            ActionRow(Icons.Filled.Add, stringResource(R.string.palette_new_profile)) {
                store.paletteDuplicateGamepadProfile(ARROW_KEYS_PROFILE_ID, newProfileName)
                onChanged()
            }
        }
        Text(
            stringResource(R.string.gamepad_page_footer),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 4.dp),
        )
    }
}

/**
 * The game controllers Android finds now (a game pad or a joystick that is not this device's own touch screen), to check
 * that one was found; read again when one connects or goes.
 */
@Composable
private fun ConnectedControllersGroup() {
    val context = LocalContext.current
    val inputManager = remember { context.getSystemService(InputManager::class.java) }
    fun read(): List<String> = InputDevice.getDeviceIds().toList().mapNotNull { InputDevice.getDevice(it) }
        .filter { device ->
            !device.isVirtual && (device.sources and InputDevice.SOURCE_GAMEPAD == InputDevice.SOURCE_GAMEPAD ||
                device.sources and InputDevice.SOURCE_JOYSTICK == InputDevice.SOURCE_JOYSTICK)
        }
        .map { it.name }
    var names by remember { mutableStateOf(read()) }
    DisposableEffect(inputManager) {
        val listener = object : InputManager.InputDeviceListener {
            override fun onInputDeviceAdded(deviceId: Int) { names = read() }
            override fun onInputDeviceRemoved(deviceId: Int) { names = read() }
            override fun onInputDeviceChanged(deviceId: Int) { names = read() }
        }
        inputManager?.registerInputDeviceListener(listener, null)
        onDispose { inputManager?.unregisterInputDeviceListener(listener) }
    }
    SettingsGroup(header = stringResource(R.string.gamepad_connected_header)) {
        if (names.isEmpty()) {
            Text(
                stringResource(R.string.gamepad_none_connected),
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(16.dp),
            )
        }
        names.forEachIndexed { index, name ->
            if (index > 0) RowDivider()
            Text(name, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(16.dp))
        }
    }
}

/** Settings › App Settings (G-95; the iPad's `AppSettingsList`): every app that remembers something; a row opens its controls. */
@Composable
internal fun AppSettingsPage(store: SettingsStore, revision: Int, onOpen: (AppTarget) -> Unit, onChanged: () -> Unit) {
    val assignments = remember(revision) { store.paletteAssignments() }
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        SettingsGroup(header = stringResource(R.string.palette_apps_header), footer = stringResource(R.string.palette_apps_footer)) {
            if (assignments.isEmpty()) {
                Text(
                    stringResource(R.string.palette_no_apps),
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(16.dp),
                )
            }
            assignments.forEachIndexed { index, entry ->
                if (index > 0) RowDivider()
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 52.dp)
                        .clickable(role = Role.Button) { onOpen(AppTarget(entry.appKey, entry.appName)) }
                        .padding(start = 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(entry.appName, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    val presetName = presetDisplayName(entry.presetName, entry.isPresetBuiltIn)
                    val withFloating = if (entry.isFloating) stringResource(R.string.palette_floating_named, presetName) else presetName
                    val withGamepad = entry.gamepadProfileName?.let {
                        stringResource(R.string.palette_assignment_gamepad, withFloating, gamepadProfileDisplayName(it, entry.isGamepadProfileBuiltIn))
                    } ?: withFloating
                    // As the iPad's summary (`KeyPaletteSettingsView.summary`).
                    val summary = if (entry.showsVirtualGamepad) stringResource(R.string.palette_assignment_virtual_gamepad, withGamepad) else withGamepad
                    val touchName = entry.touchIsTrackpad?.let { stringResource(if (it) R.string.touch_trackpad else R.string.touch_touch) }
                    val summaryWithTouch = if (touchName != null) "$summary · $touchName" else summary
                    Text(
                        summaryWithTouch,
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        modifier = Modifier.widthIn(max = 260.dp),
                    )
                    IconButton(onClick = {
                        store.paletteRemoveAssignment(entry.appKey)
                        onChanged()
                    }) {
                        Icon(Icons.Filled.Close, contentDescription = stringResource(R.string.palette_remove_app), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
    }
}

/** How many keys a preset row shows as caps; the rest is an ellipsis. */
private const val PRESET_SHOWN_KEYS = 8

@Composable
private fun PresetRow(preset: PalettePresetInfo, onClick: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(presetDisplayName(preset.name, preset.isBuiltIn), style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            // The keys as small key caps (the first few), as they are on the palette.
            val caps = preset.caps.map { partName(it) }
            Row(
                modifier = Modifier.padding(top = 4.dp).semantics { contentDescription = caps.joinToString(", ") },
                horizontalArrangement = Arrangement.spacedBy(3.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                caps.take(PRESET_SHOWN_KEYS).forEach { KeyCapChip(it, isCompact = true) }
                if (caps.size > PRESET_SHOWN_KEYS) Text("…", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** A row that does something, in the brand color (`Button(…, systemImage:)` of a form). */
@Composable
private fun ActionRow(icon: ImageVector, text: String, isDestructive: Boolean = false, onClick: () -> Unit) {
    val color = if (isDestructive) MaterialTheme.colorScheme.error else MaterialTheme.brand.brand
    Row(
        modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).clickable(role = Role.Button, onClick = onClick).padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Icon(icon, contentDescription = null, tint = color, modifier = Modifier.size(22.dp))
        Text(text, style = MaterialTheme.typography.bodyLarge, color = color)
    }
}

/** A key as the bar draws it: its cap in a small rounded box. */
@Composable
private fun KeyCap(text: String) {
    Box(
        modifier = Modifier
            .heightIn(min = 30.dp)
            .widthIn(min = 40.dp)
            .background(MaterialTheme.colorScheme.surfaceVariant, RoundedCornerShape(6.dp))
            .padding(horizontal = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(text, style = MaterialTheme.typography.bodyMedium, maxLines = 1)
    }
}

@Composable
private fun PresetEditorPage(store: SettingsStore, id: String, revision: Int, onRoute: (String?) -> Unit, onChanged: () -> Unit) {
    val preset = remember(revision, id) { store.palettePresets().firstOrNull { it.id == id } }
    if (preset == null) {
        // Deleted (or never there): back to the list.
        LaunchedEffect(Unit) { onRoute(PaletteRoute.LIST) }
        return
    }
    val keys = remember(revision, id) { store.palettePresetKeys(id) }
    val shownName = presetDisplayName(preset.name, preset.isBuiltIn)
    val copyName = stringResource(R.string.palette_copy_of, shownName)
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        if (!preset.isBuiltIn) {
            var name by rememberSaveable(id) { mutableStateOf(preset.name) }
            SettingsGroup {
                OutlinedTextField(
                    value = name,
                    onValueChange = {
                        name = it
                        store.paletteRename(id, it)
                        onChanged()
                    },
                    label = { Text(stringResource(R.string.palette_name)) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth().padding(12.dp),
                )
            }
        }
        SettingsGroup(
            header = stringResource(R.string.palette_keys_header),
            footer = if (preset.isBuiltIn) stringResource(R.string.palette_builtin_footer) else null,
        ) {
            keys.forEachIndexed { index, key ->
                if (index > 0) RowDivider()
                KeyRow(
                    key = key,
                    controls = if (preset.isBuiltIn) null else KeyRowControls(
                        onEdit = { onRoute(PaletteRoute.edit(id, index)) },
                        canMoveUp = index > 0,
                        canMoveDown = index < keys.size - 1,
                        onMoveUp = { store.paletteMoveKey(id, index.toUInt(), (index - 1).toUInt()); onChanged() },
                        onMoveDown = { store.paletteMoveKey(id, index.toUInt(), (index + 1).toUInt()); onChanged() },
                        onRemove = { store.paletteRemoveKey(id, index.toUInt()); onChanged() },
                    ),
                )
            }
            if (!preset.isBuiltIn) {
                if (keys.isNotEmpty()) RowDivider()
                ActionRow(Icons.Filled.Add, stringResource(R.string.palette_add_key)) { onRoute(PaletteRoute.add(id)) }
            }
        }
        SettingsGroup {
            ActionRow(Icons.Filled.ContentCopy, stringResource(R.string.palette_duplicate)) {
                store.paletteDuplicate(id, copyName)
                onChanged()
            }
            if (!preset.isBuiltIn) {
                RowDivider()
                ActionRow(Icons.Filled.Delete, stringResource(R.string.palette_delete), isDestructive = true) {
                    store.paletteDelete(id)
                    onRoute(PaletteRoute.LIST)
                }
            }
        }
    }
}

/** One game controller profile (`GamepadProfileEditor`): the key of each control, which the user's profiles let change and clear. */
@Composable
private fun ProfileEditorPage(store: SettingsStore, id: String, revision: Int, onRoute: (String?) -> Unit, onChanged: () -> Unit) {
    val profile = remember(revision, id) { store.paletteGamepadProfiles().firstOrNull { it.id == id } }
    if (profile == null) {
        LaunchedEffect(Unit) { onRoute(PaletteRoute.LIST) }
        return
    }
    val controls = remember(revision, id) { store.paletteGamepadControls(id) }
    val shownName = gamepadProfileDisplayName(profile.name, profile.isBuiltIn)
    val copyName = stringResource(R.string.palette_copy_of, shownName)
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        if (!profile.isBuiltIn) {
            var name by rememberSaveable(id) { mutableStateOf(profile.name) }
            SettingsGroup {
                OutlinedTextField(
                    value = name,
                    onValueChange = {
                        name = it
                        store.paletteRenameGamepadProfile(id, it)
                        onChanged()
                    },
                    label = { Text(stringResource(R.string.palette_name)) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth().padding(12.dp),
                )
            }
        }
        // A profile of the user's own: tap a control on the picture to choose its key (the rows below do the same).
        if (!profile.isBuiltIn) {
            SettingsGroup {
                GamepadPickerCanvas(
                    litId = null,
                    onPick = { controlId -> onRoute(PaletteRoute.bind(id, controlId)) },
                    modifier = Modifier.fillMaxWidth().padding(12.dp),
                )
            }
        }
        SettingsGroup(
            header = stringResource(R.string.palette_controls_header),
            footer = if (profile.isBuiltIn) stringResource(R.string.palette_builtin_profile_footer) else null,
        ) {
            controls.forEachIndexed { index, control ->
                if (index > 0) RowDivider()
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 52.dp)
                        .then(
                            if (profile.isBuiltIn) Modifier
                            else Modifier.clickable(role = Role.Button) { onRoute(PaletteRoute.bind(id, control.id)) },
                        )
                        .padding(start = 16.dp, end = if (profile.isBuiltIn || control.binding == null) 16.dp else 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    // Where the control is on a game controller, then its name.
                    GamepadLocatorCanvas(control.id, modifier = Modifier.width(64.dp))
                    Text(controlName(control.name), style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    val binding = control.binding
                    if (binding != null) {
                        KeyCap(if (binding.title != null) binding.cap else partCap(binding))
                        if (!profile.isBuiltIn) {
                            IconButton(onClick = {
                                store.paletteBindGamepadControl(id, control.id, null)
                                onChanged()
                            }) {
                                Icon(Icons.Filled.Close, contentDescription = stringResource(R.string.palette_clear), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    } else {
                        Text(stringResource(R.string.palette_none), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
        SettingsGroup {
            ActionRow(Icons.Filled.ContentCopy, stringResource(R.string.palette_duplicate)) {
                store.paletteDuplicateGamepadProfile(id, copyName)
                onChanged()
            }
            if (!profile.isBuiltIn) {
                RowDivider()
                ActionRow(Icons.Filled.Delete, stringResource(R.string.palette_delete_profile), isDestructive = true) {
                    store.paletteDeleteGamepadProfile(id)
                    onRoute(PaletteRoute.LIST)
                }
            }
        }
    }
}

private class KeyRowControls(
    /** Opens the picker on the key, to change it or its label. */
    val onEdit: () -> Unit,
    val canMoveUp: Boolean,
    val canMoveDown: Boolean,
    val onMoveUp: () -> Unit,
    val onMoveDown: () -> Unit,
    val onRemove: () -> Unit,
)

@Composable
private fun KeyRow(key: PaletteKeyInfo, controls: KeyRowControls?) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .padding(end = if (controls == null) 16.dp else 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        // Only the key and its name open the picker: a tap on a ↑ / ↓ that cannot move the key must not fall through to it.
        Row(
            modifier = Modifier
                .weight(1f)
                .heightIn(min = 52.dp)
                .then(if (controls == null) Modifier else Modifier.clickable(role = Role.Button, onClick = controls.onEdit))
                .padding(start = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            KeyCap(if (key.title != null) key.cap else partCap(key))
            Text(
                keyLabel(key),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (controls != null) {
            IconButton(onClick = controls.onMoveUp, enabled = controls.canMoveUp) {
                Icon(Icons.Filled.ArrowUpward, contentDescription = stringResource(R.string.palette_move_up))
            }
            IconButton(onClick = controls.onMoveDown, enabled = controls.canMoveDown) {
                Icon(Icons.Filled.ArrowDownward, contentDescription = stringResource(R.string.palette_move_down))
            }
            IconButton(onClick = controls.onRemove) {
                Icon(Icons.Filled.Delete, contentDescription = stringResource(R.string.palette_remove_key), tint = MaterialTheme.colorScheme.error)
            }
        }
    }
}

/** A mouse action's cap is its English name; shown in the app's language. */
@Composable
private fun partCap(key: PaletteKeyInfo): String = if (key.cap == key.spokenParts.singleOrNull()) partName(key.cap) else key.cap

/** The kinds of key the picker adds. */
private enum class PickerKind(val label: Int) {
    Combination(R.string.palette_kind_combination),
    Special(R.string.palette_kind_special),
    Modifier(R.string.palette_kind_modifier),
    Mouse(R.string.palette_kind_mouse),
    Text(R.string.palette_kind_text),
}

/**
 * The kind the picker opens in for [spec]: Rust decides (`palette_picker_kind`, the shared `KeyPalettePickerSelection`,
 * A-62), so a special key with modifiers opens as a combination as on the iPad.
 */
private fun pickerKind(spec: PaletteKeySpec): PickerKind = when (palettePickerKind(spec)) {
    PaletteKeyKind.COMBINATION -> PickerKind.Combination
    PaletteKeyKind.SPECIAL -> PickerKind.Special
    PaletteKeyKind.MODIFIER -> PickerKind.Modifier
    PaletteKeyKind.MOUSE -> PickerKind.Mouse
    PaletteKeyKind.TEXT -> PickerKind.Text
}

/**
 * Chooses a key (`KeyPaletteKeyPicker`): a combination of modifiers and a key, a special key, a modifier, a mouse action or
 * text, with an optional label. [onPick] gets it: added to a preset, or bound to a control of a game controller profile.
 * It opens on [initial] (the key a control has, whose row the lists mark), else on ⌃C.
 */
@Composable
private fun KeyPickerPage(store: SettingsStore, initial: PaletteKeySpec? = null, onPick: (PaletteKeySpec) -> Unit) {
    val options = remember { store.paletteKeyOptions() }
    val opensAs = remember(initial) { initial?.let(::pickerKind) }
    var kind by rememberSaveable { mutableStateOf(opensAs ?: PickerKind.Combination) }
    var modifierIds by rememberSaveable {
        mutableStateOf(if (initial?.kind == PaletteKeyKind.COMBINATION || initial?.kind == PaletteKeyKind.SPECIAL) initial.modifiers else listOf("control"))
    }
    var target by rememberSaveable {
        mutableStateOf(
            when (initial?.kind) {
                PaletteKeyKind.COMBINATION -> "c:${initial.target}"
                PaletteKeyKind.SPECIAL -> "s:${initial.target}"
                else -> "c:c"
            },
        )
    }
    var text by rememberSaveable { mutableStateOf(if (initial?.kind == PaletteKeyKind.TEXT) initial.target else "") }
    var title by rememberSaveable { mutableStateOf(initial?.title.orEmpty()) }
    // The id of the opened key in the list of its kind, which gets a checkmark.
    fun currentId(listKind: PaletteKeyKind): String? =
        initial?.takeIf { it.kind == listKind && (listKind != PaletteKeyKind.SPECIAL || opensAs == PickerKind.Special) }?.target

    fun finish(spec: PaletteKeySpec) {
        onPick(spec.copy(title = title.trim().ifEmpty { null }))
    }

    val specialByTarget = options.specials.associateBy { "s:${it.id}" }
    // What the combination looks like on the bar, for the button.
    val combinationCap = options.modifiers.filter { it.id in modifierIds }.joinToString("") { it.cap } +
        (if (target.startsWith("c:")) target.removePrefix("c:").uppercase() else specialByTarget[target]?.cap.orEmpty())

    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        SettingsGroup {
            PickerRow(
                title = stringResource(R.string.palette_kind),
                options = PickerKind.entries.map { it to stringResource(it.label) },
                selected = kind,
                onSelect = { kind = it },
            )
        }
        when (kind) {
            PickerKind.Combination -> SettingsGroup {
                options.modifiers.forEach { option ->
                    SwitchRow(
                        label = "${option.cap}  ${partName(option.name)}",
                        checked = option.id in modifierIds,
                        onChange = { isOn -> modifierIds = if (isOn) modifierIds + option.id else modifierIds - option.id },
                    )
                    RowDivider()
                }
                PickerRow(
                    title = stringResource(R.string.palette_key),
                    options = options.characters.map { "c:$it" to it.uppercase() } +
                        options.specials.map { "s:${it.id}" to partName(it.name) },
                    selected = target,
                    onSelect = { target = it },
                )
                RowDivider()
                ActionRow(Icons.Filled.Add, stringResource(R.string.palette_add_named, combinationCap)) {
                    val isCharacter = target.startsWith("c:")
                    finish(
                        PaletteKeySpec(
                            kind = if (isCharacter) PaletteKeyKind.COMBINATION else PaletteKeyKind.SPECIAL,
                            target = target.substringAfter(':'),
                            modifiers = modifierIds,
                            title = null,
                        ),
                    )
                }
            }
            PickerKind.Special -> OptionList(options.specials, currentId(PaletteKeyKind.SPECIAL)) {
                finish(PaletteKeySpec(PaletteKeyKind.SPECIAL, it.id, emptyList(), null))
            }
            PickerKind.Modifier -> OptionList(options.modifiers, currentId(PaletteKeyKind.MODIFIER)) {
                finish(PaletteKeySpec(PaletteKeyKind.MODIFIER, it.id, emptyList(), null))
            }
            PickerKind.Mouse -> SettingsGroup(footer = stringResource(R.string.palette_mouse_footer)) {
                OptionRows(options.mouse, currentId(PaletteKeyKind.MOUSE)) { finish(PaletteKeySpec(PaletteKeyKind.MOUSE, it.id, emptyList(), null)) }
            }
            PickerKind.Text -> SettingsGroup {
                OutlinedTextField(
                    value = text,
                    onValueChange = { text = it },
                    label = { Text(stringResource(R.string.palette_text_to_send)) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth().padding(12.dp),
                )
                RowDivider()
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 52.dp)
                        .clickable(enabled = text.isNotEmpty(), role = Role.Button) {
                            finish(PaletteKeySpec(PaletteKeyKind.TEXT, text, emptyList(), null))
                        }
                        .padding(horizontal = 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        stringResource(R.string.palette_add),
                        style = MaterialTheme.typography.bodyLarge,
                        color = if (text.isNotEmpty()) MaterialTheme.brand.brand else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
        SettingsGroup(footer = stringResource(R.string.palette_label_footer)) {
            OutlinedTextField(
                value = title,
                onValueChange = { title = it },
                label = { Text(stringResource(R.string.palette_label)) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(12.dp),
            )
        }
    }
}

@Composable
private fun OptionList(options: List<PaletteKeyOption>, currentId: String?, onChoose: (PaletteKeyOption) -> Unit) {
    SettingsGroup { OptionRows(options, currentId, onChoose) }
}

/** The choices of a kind, each as a cap and its name: tapping one adds it. The one whose id is [currentId] has a checkmark. */
@Composable
private fun OptionRows(options: List<PaletteKeyOption>, currentId: String?, onChoose: (PaletteKeyOption) -> Unit) {
    options.forEachIndexed { index, option ->
        if (index > 0) RowDivider()
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 52.dp)
                .clickable(role = Role.Button) { onChoose(option) }
                .semantics { selected = option.id == currentId }
                .padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            // A mouse action's cap is its name, which is shown in the app's language.
            KeyCap(if (option.cap == option.name) partName(option.cap) else option.cap)
            Text(
                partName(option.name),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
            if (option.id == currentId) {
                Icon(Icons.Filled.Check, contentDescription = null, tint = MaterialTheme.brand.brand)
            }
        }
    }
}
