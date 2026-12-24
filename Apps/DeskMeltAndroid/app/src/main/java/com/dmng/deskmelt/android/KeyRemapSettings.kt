package com.dmng.deskmelt.android

import android.view.KeyEvent
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import uniffi.dm_android.KeyLayout
import uniffi.dm_android.RemapPlatform
import uniffi.dm_android.SettingsStore

/** The modifier bits of `key_remap_add` (`key_remap_api.rs`: `MODIFIER_*`). */
private const val MODIFIER_SHIFT = 1
private const val MODIFIER_CONTROL = 2
private const val MODIFIER_OPTION = 4
private const val MODIFIER_COMMAND = 8

/** The wire code the 半角/全角 key has when the keyboard is not known to be a Japanese one (`kVK_ANSI_Grave`). */
private const val WIRE_GRAVE = 0x32

/** The `RemapModifier` bits of the modifiers a key event had: Ctrl is ⌃, Alt is ⌥, Shift is ⇧ and Meta (the Windows key) is ⌘. */
internal fun remapModifiersOf(metaState: Int): Int {
    var bits = 0
    if (metaState and KeyEvent.META_SHIFT_ON != 0) bits = bits or MODIFIER_SHIFT
    if (metaState and KeyEvent.META_CTRL_ON != 0) bits = bits or MODIFIER_CONTROL
    if (metaState and KeyEvent.META_ALT_ON != 0) bits = bits or MODIFIER_OPTION
    if (metaState and KeyEvent.META_META_ON != 0) bits = bits or MODIFIER_COMMAND
    return bits
}

/**
 * Settings › Keyboard › Key Mapping (A-44), laid out like the iPad's `KeyRemapSettingsView`: which keys of the keyboard
 * attached to this device are sent as other keys (or a key with modifiers), one set for the servers that are Macs and one for
 * those that are Windows PCs. "Add Mapping…" asks for the key to map and then the key to send: by pressing it (with its
 * modifiers, or with the modifiers switched on), or by choosing it from the keys a keyboard may not have (英数, かな, 変換 …).
 * [revision] and [onChanged] make the page read the store again after a change.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun KeyRemapSettings(store: SettingsStore, layout: KeyLayout, revision: Int, onChanged: () -> Unit) {
    var platformName by rememberSaveable { mutableStateOf(RemapPlatform.MAC_SERVER.name) }
    val platform = RemapPlatform.valueOf(platformName)
    var isAdding by rememberSaveable { mutableStateOf(false) }
    val rules = remember(platform, revision) { store.keyRemapRules(platform) }
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        SettingsGroup(footer = stringResource(R.string.key_remap_footer)) {
            val options = listOf(
                RemapPlatform.MAC_SERVER to stringResource(R.string.key_remap_mac_server),
                RemapPlatform.WINDOWS_SERVER to stringResource(R.string.key_remap_windows_server),
            )
            SingleChoiceSegmentedButtonRow(modifier = Modifier.fillMaxWidth().padding(12.dp)) {
                options.forEachIndexed { index, (option, label) ->
                    SegmentedButton(
                        selected = option == platform,
                        onClick = { platformName = option.name },
                        shape = SegmentedButtonDefaults.itemShape(index, options.size),
                    ) { Text(label) }
                }
            }
        }
        SettingsGroup {
            if (rules.isEmpty()) {
                Text(
                    stringResource(R.string.key_remap_none),
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 16.dp, vertical = 14.dp),
                )
            }
            rules.forEachIndexed { index, rule ->
                if (index > 0) HorizontalDivider()
                Row(
                    modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(start = 16.dp, end = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    KeyRuleCaps(rule.fromName, rule.toName, modifier = Modifier.weight(1f).padding(vertical = 8.dp))
                    IconButton(onClick = {
                        store.keyRemapRemove(platform, rule.fromCode)
                        onChanged()
                    }) { Icon(Icons.Filled.Delete, contentDescription = stringResource(R.string.key_remap_delete)) }
                }
            }
        }
        SettingsGroup { ActionRow(stringResource(R.string.key_remap_add)) { isAdding = true } }
    }
    if (isAdding) {
        KeyRemapAddDialog(store, platform, layout, onDone = { isAdding = false; onChanged() }, onCancel = { isAdding = false })
    }
}

/** A row that is a button of its own, in the brand colour (the iPad's `Button` row of a form). */
@Composable
private fun ActionRow(label: String, onClick: () -> Unit) {
    Row(
        modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).clickable(role = Role.Button, onClick = onClick).padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.brand.brand)
    }
}

/** The modifiers the add sheet can switch on, in the Mac's order: the symbol and its bit. */
private val MODIFIER_TOGGLES = listOf("⌃" to MODIFIER_CONTROL, "⌥" to MODIFIER_OPTION, "⇧" to MODIFIER_SHIFT, "⌘" to MODIFIER_COMMAND)

/**
 * The two steps of adding a rule, laid out like the iPad's `KeyRemapAddSheet`: the key to map (pressed), then the key to send
 * (pressed with its modifiers, or chosen from the keys a keyboard may not have, with the modifiers switched on). The system
 * keeps some chords (Win+A opens an assistant), so the modifiers can be switched on instead of pressed.
 */
@Composable
private fun KeyRemapAddDialog(store: SettingsStore, platform: RemapPlatform, layout: KeyLayout, onDone: () -> Unit, onCancel: () -> Unit) {
    var fromCode by rememberSaveable { mutableIntStateOf(-1) }
    var messageId by rememberSaveable { mutableIntStateOf(0) }
    var switchedOn by rememberSaveable { mutableIntStateOf(0) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val message = when (messageId) {
        1 -> stringResource(R.string.key_remap_cannot)
        2 -> stringResource(R.string.key_remap_same)
        else -> null
    }

    fun add(toCode: Int, modifiers: Int) {
        if (store.keyRemapAdd(platform, fromCode.toUShort(), toCode.toUShort(), (modifiers or switchedOn).toUInt())) onDone() else messageId = 2
    }

    // The keys of the keyboard are taken here and go nowhere else (the dialog is a window of its own, with the focus).
    fun onKey(event: KeyEvent): Boolean {
        if (event.action != KeyEvent.ACTION_DOWN) return true
        if (event.repeatCount > 0) return true
        val code = store.keyRemapCapturedKey(event.scanCode, event.keyCode)?.toInt()
        if (code == null) {
            // A modifier key alone only prepares the key that comes with it: nothing to say while the target is asked for.
            if (fromCode < 0 || !KeyEvent.isModifierKey(event.keyCode)) messageId = 1
            return true
        }
        messageId = 0
        if (fromCode < 0) fromCode = code else add(code, remapModifiersOf(event.metaState))
        return true
    }

    Dialog(onDismissRequest = onCancel, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(
            shape = BrandShapes.Card,
            color = MaterialTheme.colorScheme.background,
            modifier = Modifier.widthIn(max = 560.dp).fillMaxWidth(0.92f).heightIn(max = 640.dp),
        ) {
            Column(
                modifier = Modifier.focusRequester(focus).focusable().onPreviewKeyEvent { onKey(it.nativeKeyEvent) },
            ) {
                // The sheet's bar: Cancel at the start, the title in the middle (the iPad's navigation bar).
                Row(modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    TextButton(onClick = onCancel) { Text(stringResource(R.string.key_remap_cancel)) }
                    Text(
                        stringResource(R.string.key_remap_add),
                        style = MaterialTheme.typography.titleMedium,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.weight(1f),
                    )
                    Spacer(Modifier.width(72.dp))
                }
                Column(
                    modifier = Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(20.dp),
                ) {
                    if (fromCode >= 0) {
                        SettingsGroup {
                            Text(
                                stringResource(R.string.key_remap_mapping, store.keyRemapName(fromCode.toUShort())),
                                style = MaterialTheme.typography.bodyLarge,
                                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp),
                            )
                            HorizontalDivider()
                            Text(
                                stringResource(R.string.key_remap_press_to),
                                style = MaterialTheme.typography.bodyLarge,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp),
                            )
                        }
                        SettingsGroup {
                            Row(
                                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp),
                            ) {
                                MODIFIER_TOGGLES.forEach { (symbol, bit) ->
                                    FilterChip(
                                        selected = switchedOn and bit != 0,
                                        onClick = { switchedOn = switchedOn xor bit },
                                        label = { Text(symbol, style = MaterialTheme.typography.titleMedium) },
                                    )
                                }
                            }
                        }
                        SettingsGroup {
                            store.keyRemapChoices().forEachIndexed { index, choice ->
                                if (index > 0) HorizontalDivider()
                                ActionRow(choice.name) { add(choice.code.toInt(), 0) }
                            }
                        }
                    } else {
                        SettingsGroup {
                            Text(
                                stringResource(R.string.key_remap_press_from),
                                style = MaterialTheme.typography.bodyLarge,
                                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp),
                            )
                        }
                    }
                    if (fromCode == WIRE_GRAVE && layout == KeyLayout.AUTOMATIC) {
                        Text(stringResource(R.string.key_remap_grave_hint), style = MaterialTheme.typography.bodySmall)
                    }
                    if (message != null) {
                        SettingsGroup {
                            Text(
                                message,
                                color = MaterialTheme.colorScheme.error,
                                style = MaterialTheme.typography.bodyLarge,
                                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp),
                            )
                        }
                    }
                }
            }
        }
    }
}
