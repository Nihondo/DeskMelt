package com.dmng.deskmelt.android

import android.view.KeyEvent
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import uniffi.dm_android.IdentifyOutcome
import uniffi.dm_android.IdentifyStep
import uniffi.dm_android.KeyboardIdentifier

/**
 * "Identify Keyboard" (A-47), as the Keyboard Setup Assistant of macOS asks: the key next to the left Shift key, then the one next
 * to the right Shift key, and the layout of the keyboard follows (`dm_client_core::keyboard_identification`). Only the keys of
 * the keyboard asked about count: the keys of another device, and the keys of the screen itself, are no evidence about it.
 * It is a window of its own, so the keys do not reach the remote window while it is up.
 */
@Composable
fun KeyboardIdentificationDialog(model: ClientViewModel, request: KeyboardIdentificationRequest) {
    val identifier = remember(request) { KeyboardIdentifier() }
    var step by remember(request) { mutableStateOf(identifier.step()) }
    var isWrong by remember(request) { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(request) { focus.requestFocus() }
    val found = (step as? IdentifyStep.Finished)?.keyboardType

    fun onKey(event: KeyEvent): Boolean {
        // The keys of another device go their way (the system's Back among them).
        if (event.device?.descriptor != request.descriptor) return false
        // Back and Escape close the dialog, and with the result in view the keys are the screen's again (Tab, Enter and the arrows
        // reach Done and Start Over): neither is a key that tells a layout.
        if (event.keyCode == KeyEvent.KEYCODE_ESCAPE) {
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) model.dismissKeyboardIdentification()
            return true
        }
        if (event.keyCode == KeyEvent.KEYCODE_BACK || found != null) return false
        if (event.action != KeyEvent.ACTION_DOWN || event.repeatCount > 0) return true
        when (identifier.press(event.scanCode, event.keyCode)) {
            is IdentifyOutcome.Next, is IdentifyOutcome.Identified -> {
                isWrong = false
                step = identifier.step()
            }
            is IdentifyOutcome.WrongKey -> isWrong = true
            is IdentifyOutcome.Ignored -> Unit
        }
        return true
    }

    Dialog(onDismissRequest = { model.dismissKeyboardIdentification() }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(
            shape = BrandShapes.Card,
            color = MaterialTheme.colorScheme.background,
            modifier = Modifier.widthIn(max = 560.dp).fillMaxWidth(0.92f).heightIn(max = 640.dp),
        ) {
            Column(modifier = Modifier.focusRequester(focus).focusable().onPreviewKeyEvent { onKey(it.nativeKeyEvent) }) {
                // The sheet's bar: Skip (or Cancel, where it was opened from the settings) at the start, the title in the middle.
                Row(modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    TextButton(onClick = { model.dismissKeyboardIdentification() }) {
                        Text(stringResource(if (request.isAutomatic) R.string.keyboard_identify_skip else R.string.cancel))
                    }
                    Text(
                        stringResource(R.string.keyboard_identify_title),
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
                    // A dialog that came up by itself says why (a keyboard was just attached; nobody asked).
                    if (request.isAutomatic) {
                        Text(
                            stringResource(R.string.keyboard_identify_why),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp),
                        )
                    }
                    SettingsGroup {
                        Text(
                            request.name,
                            style = MaterialTheme.typography.bodyLarge,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp),
                        )
                        HorizontalDivider()
                        KeyboardIdentificationFigure(step)
                        Text(
                            when {
                                found != null -> stringResource(R.string.keyboard_identify_result, layoutName(found))
                                step is IdentifyStep.LeftOfRightShift -> stringResource(R.string.keyboard_identify_left_of_right_shift)
                                else -> stringResource(R.string.keyboard_identify_right_of_left_shift)
                            },
                            style = MaterialTheme.typography.bodyLarge,
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp),
                        )
                    }
                    if (isWrong && found == null) {
                        SettingsGroup {
                            Text(
                                stringResource(R.string.keyboard_identify_wrong_key),
                                color = MaterialTheme.colorScheme.error,
                                style = MaterialTheme.typography.bodyLarge,
                                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp),
                            )
                        }
                    }
                    if (found != null) {
                        SettingsGroup {
                            Row(modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp)) {
                                TextButton(onClick = {
                                    identifier.reset()
                                    step = identifier.step()
                                    isWrong = false
                                }) { Text(stringResource(R.string.keyboard_identify_start_over)) }
                                Spacer(Modifier.weight(1f))
                                TextButton(onClick = { model.finishKeyboardIdentification(found) }) { Text(stringResource(R.string.settings_close)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/** The name of a layout as the settings give it (`layout_jis` …), by keyboard type: 40 ANSI, 41 ISO, 42 JIS. */
@Composable
internal fun layoutName(keyboardType: UInt): String = stringResource(
    when (keyboardType) {
        42u -> R.string.layout_jis
        41u -> R.string.layout_iso
        else -> R.string.layout_ansi
    },
)
