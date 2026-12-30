package com.dmng.deskmelt.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Devices
import androidx.compose.material.icons.filled.Window
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.remember
import androidx.compose.foundation.layout.size
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import java.text.Normalizer
import uniffi.dm_android.ConnectionState
import uniffi.dm_android.PairingLinkInfo
import uniffi.dm_android.SavedServerEntry
import uniffi.dm_android.ServerKind
import uniffi.dm_android.parsePairingLink

/**
 * The saved servers (A-04, A-21), as the iPad's server list: a bar with the settings, the servers (tap to connect with the
 * code kept in the Keystore, press and hold to connect or forget), and Add Server at the bottom.
 */
/**
 * The buttons at the end of a screen's bar: the way back to the stage while windows are open (the iPad's "Windows (n)"
 * button) and the settings.
 */
@Composable
internal fun RowScope.StageAndSettingsButtons(model: ClientViewModel) {
    val openCount = model.openWindowCount()
    if (openCount > 0) {
        BrandButton(onClick = { model.returnToStage() }) {
            Icon(Icons.Filled.Window, contentDescription = null, modifier = Modifier.size(18.dp))
            Text(stringResource(R.string.windows_with_count, openCount), maxLines = 1)
        }
    }
    CircleIconButton(
        onClick = { model.openSettings() },
        icon = Icons.Filled.Settings,
        contentDescription = stringResource(R.string.settings_title),
        tint = MaterialTheme.brand.brand,
    )
}

/**
 * [isSidebar]: the list is the left pane of the two-pane layout ([ServersHome]); it has no bar of its own (the detail's bar
 * has the buttons) and the server being viewed is outlined, as the sidebar's selection is on the iPad.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ServersScreen(model: ClientViewModel, onAdd: () -> Unit, onConnect: (SavedServerEntry) -> Unit, isSidebar: Boolean = false) {
    LaunchedEffect(Unit) { model.refreshServers() }
    Column(modifier = Modifier.fillMaxSize()) {
        if (!isSidebar) ScreenTopBar(title = "", onBack = null) { StageAndSettingsButtons(model) }
        if (model.savedServers.isEmpty() && !isSidebar) {
            ContentUnavailable(
                icon = Icons.Filled.Devices,
                title = stringResource(R.string.no_server_selected),
                description = stringResource(R.string.no_server_hint),
                modifier = Modifier.weight(1f).padding(top = 48.dp),
            ) {
                BrandButton(onClick = onAdd) { Text(stringResource(R.string.add_server)) }
            }
        } else {
            LazyColumn(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(8.dp),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 16.dp),
            ) {
                item {
                    Text(
                        stringResource(R.string.servers_title),
                        style = MaterialTheme.typography.labelLarge,
                        fontWeight = FontWeight.SemiBold,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = 4.dp, vertical = 4.dp),
                    )
                }
                items(model.savedServers, key = { it.id }) { server ->
                    var isMenuOpen by remember { mutableStateOf(false) }
                    val state = model.connections[server.id]?.snapshot?.state
                    val isSelected = isSidebar && model.viewedServerId == server.id
                    Box {
                        DeskMeltCard(
                            borderColor = if (isSelected) MaterialTheme.brand.brand else MaterialTheme.brand.cardBorder,
                            borderWidth = if (isSelected) 2.dp else 1.dp,
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(BrandShapes.Card)
                                .combinedClickable(onClick = { onConnect(server) }, onLongClick = { isMenuOpen = true }),
                            contentPadding = 12.dp,
                        ) {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                ServerIcon(server.platform, size = 40.dp)
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(server.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(
                                        "${server.host}:${server.port}",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 1,
                                        overflow = TextOverflow.MiddleEllipsis,
                                    )
                                    if (!server.hasCode) {
                                        Text(stringResource(R.string.code_missing), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                                    }
                                }
                                val snapshot = model.connections[server.id]?.snapshot
                                if (state is ConnectionState.Connected && snapshot?.isScreenLocked == true) LockMark() else ConnectionDot(connectionColor(state))
                            }
                        }
                        DropdownMenu(expanded = isMenuOpen, onDismissRequest = { isMenuOpen = false }) {
                            if (model.isConnectedTo(server.id)) {
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.disconnect)) },
                                    onClick = { isMenuOpen = false; model.disconnect(server.id) },
                                )
                                model.connections[server.id]?.snapshot?.controlsElevatedWindows?.let { isOn ->
                                    DropdownMenuItem(
                                        text = { Text(stringResource(R.string.control_elevated_windows)) },
                                        trailingIcon = if (isOn) { { Icon(Icons.Filled.Check, contentDescription = null) } } else null,
                                        onClick = { isMenuOpen = false; model.setElevatedInput(!isOn, server.id) },
                                    )
                                }
                            } else {
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.connect)) },
                                    onClick = { isMenuOpen = false; onConnect(server) },
                                )
                            }
                            HorizontalDivider()
                            DropdownMenuItem(
                                text = { Text(stringResource(R.string.menu_forget_server), color = MaterialTheme.colorScheme.error) },
                                onClick = { isMenuOpen = false; model.forgetServer(server.id) },
                            )
                        }
                    }
                }
            }
            BrandButton(onClick = onAdd, modifier = Modifier.fillMaxWidth().padding(12.dp)) {
                Icon(Icons.Filled.Add, contentDescription = null, modifier = Modifier.size(20.dp))
                Text(stringResource(R.string.add_server))
            }
        }
    }
}

/**
 * The form to add a server by its address and the six digits "Pair with Code" shows on it, or its pairing code after a
 * switch (`AddServerView`, G-94). [prefillHost] and [prefillPort] fill the
 * address of a saved server; [hasSavedCode] says whether the Keystore has the code of a host, which then need not be typed.
 * [onScan] is null on a device without a camera (the Retroid Pocket has none): the QR button is then not shown.
 */
@Composable
fun AddServerScreen(
    prefillHost: String,
    prefillPort: Int,
    hasSavedCode: (host: String, port: Int) -> Boolean,
    onSubmit: (host: String, port: Int, code: String) -> Unit,
    onCancel: () -> Unit,
    onScan: (() -> Unit)?,
) {
    var host by rememberSaveable { mutableStateOf(prefillHost) }
    var port by rememberSaveable { mutableStateOf(prefillPort.toString()) }
    var code by rememberSaveable { mutableStateOf("") }
    var shortCode by rememberSaveable { mutableStateOf("") }
    // The sixteen-character pairing code instead of the six boxes.
    var usesPairingCode by rememberSaveable { mutableStateOf(false) }
    // The six boxes take the focus when they appear: the host was filled in already, or the user switched to them.
    var focusesCode by rememberSaveable { mutableStateOf(prefillHost.isNotBlank()) }
    val portNumber = port.toIntOrNull()?.takeIf { it in 1..65535 }
    // A Japanese keyboard types full-width digits and letters: make them plain ASCII (NFKC) before they are used.
    fun plain(text: String) = Normalizer.normalize(text, Normalizer.Form.NFKC).trim()
    val isCodeSaved = portNumber != null && host.isNotBlank() && hasSavedCode(plain(host), portNumber)
    val hasCode = if (usesPairingCode) {
        code.isNotBlank() || isCodeSaved
    } else {
        shortCode.length == SIX_DIGITS || (shortCode.isEmpty() && isCodeSaved)
    }
    val canSubmit = host.isNotBlank() && portNumber != null && hasCode
    val submit = { if (canSubmit) onSubmit(plain(host), portNumber, if (usesPairingCode) plain(code) else shortCode) }
    Column(modifier = Modifier.fillMaxSize().imePadding()) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(20.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            ServerIcon(ServerKind.UNKNOWN, size = 44.dp)
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(stringResource(R.string.add_server_title), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                Text(
                    stringResource(R.string.add_server_hint),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        HorizontalDivider(color = MaterialTheme.brand.cardBorder)
        Column(
            modifier = Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            // The camera reads the server's QR code: the way that needs no typing (the iPad has it above the form).
            if (onScan != null) {
                BrandButton(onClick = onScan, modifier = Modifier.fillMaxWidth()) { Text(stringResource(R.string.scan_qr_code)) }
            }
            // One under the other, as the iPad's form: host, port, pairing code.
            OutlinedTextField(
                host,
                { text ->
                    // A pairing link pasted into the host field fills in the three fields, as on the iPad and Windows (G-58,
                    // G-75 2-3).
                    val link = parsePairingLink(text)
                    if (link != null) {
                        host = link.host
                        port = link.port.toString()
                        code = link.code
                        usesPairingCode = true
                    } else {
                        host = text
                    }
                },
                label = { Text(stringResource(R.string.host_label)) },
                placeholder = { Text(stringResource(R.string.host_prompt)) },
                singleLine = true,
                // An address is ASCII: the keyboard of this type does not compose Japanese.
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false, imeAction = ImeAction.Next),
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                port,
                { port = it.filter(Char::isDigit) },
                label = { Text(stringResource(R.string.port_label)) },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Next),
                modifier = Modifier.fillMaxWidth(),
            )
            if (!usesPairingCode) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(stringResource(R.string.code_label), style = MaterialTheme.typography.bodyMedium)
                    OneTimeCodeField(shortCode, { shortCode = it }, onDone = { submit() }, focusesOnAppear = focusesCode)
                    if (isCodeSaved) {
                        Text(
                            stringResource(R.string.saved_code_note),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            } else OutlinedTextField(
                code,
                { code = it },
                label = { Text(stringResource(R.string.pairing_code_label)) },
                placeholder = { Text(if (isCodeSaved) stringResource(R.string.code_saved) else "XXXX-XXXX-XXXX-XXXX") },
                singleLine = true,
                textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace),
                // Shown as typed, in a monospaced face, as the iPad does (the code is read off the other screen and compared);
                // the password type keeps the keyboard ASCII, and it does not learn or suggest what is typed.
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { submit() }),
                modifier = Modifier.fillMaxWidth(),
            )
            TextButton(onClick = {
                usesPairingCode = !usesPairingCode
                focusesCode = true
            }) {
                Text(stringResource(if (usesPairingCode) R.string.use_six_digit_code else R.string.use_pairing_code))
            }
        }
        HorizontalDivider(color = MaterialTheme.brand.cardBorder)
        Row(
            modifier = Modifier.fillMaxWidth().padding(16.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextButton(onClick = onCancel) { Text(stringResource(R.string.cancel)) }
            BrandButton(onClick = { submit() }, enabled = canSubmit) { Text(stringResource(R.string.connect)) }
        }
    }
}

/**
 * A pairing link came from outside the app: show where it points and ask. The code in it is not shown, and nothing is
 * connected or saved until the user agrees.
 */
@Composable
fun PairingLinkDialog(link: PairingLinkInfo, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.link_title)) },
        text = {
            val name = link.name
            Text(
                if (name.isNullOrBlank()) {
                    stringResource(R.string.link_body, link.host, link.port.toInt())
                } else {
                    stringResource(R.string.link_body_named, name, link.host, link.port.toInt())
                },
            )
        },
        confirmButton = { TextButton(onClick = onConfirm) { Text(stringResource(R.string.connect)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}
