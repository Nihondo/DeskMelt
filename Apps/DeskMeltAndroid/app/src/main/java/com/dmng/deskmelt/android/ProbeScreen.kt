package com.dmng.deskmelt.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import android.view.SurfaceHolder
import android.view.SurfaceView
import uniffi.dm_android.ConnectionState
import uniffi.dm_android.Snapshot
import uniffi.dm_android.VideoSummary
import uniffi.dm_android.coreVersion

/** What the form starts with (the host and port the user used last, or what an intent carried). */
data class ProbeDefaults(val host: String, val port: String, val code: String)

/**
 * S-A2: a developer screen, not the product UI (Phase 2 replaces it). Connects with a typed host, port and pairing
 * code and lists what the server says, to find out whether the Rust core works over this device's network. Text is
 * English on purpose: it is thrown away with the screen.
 */
@Composable
fun ProbeScreen(
    model: ClientViewModel,
    defaults: ProbeDefaults,
    padScreen: Boolean = false,
    onConnect: (host: String, port: Int, code: String) -> Unit,
) {
    if (padScreen) {
        PadScreen(model)
        return
    }
    var host by rememberSaveable { mutableStateOf(defaults.host) }
    var port by rememberSaveable { mutableStateOf(defaults.port) }
    var code by rememberSaveable { mutableStateOf(defaults.code) }
    val snapshot = model.snapshot
    // The first text field takes the focus when the window opens and Gboard then covers the screen (full screen in
    // landscape): start without a focused field.
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    LaunchedEffect(Unit) {
        focusManager.clearFocus(force = true)
        keyboard?.hide()
    }

    Row(modifier = Modifier.fillMaxSize()) {
    LazyColumn(
        modifier = Modifier.weight(1f).fillMaxHeight(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item {
            Text("DeskMelt probe (A-01 S-A2)", style = MaterialTheme.typography.titleLarge)
            Text(
                "${coreVersion()} · HEVC decoder: ${if (ClientViewModel.supportsHevc()) "yes" else "no"}",
                style = MaterialTheme.typography.bodySmall,
            )
        }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                OutlinedTextField(host, { host = it }, label = { Text("Host") }, singleLine = true, modifier = Modifier.weight(1f))
                OutlinedTextField(
                    port,
                    { port = it.filter(Char::isDigit) },
                    label = { Text("Port") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    modifier = Modifier.weight(0.4f),
                )
            }
        }
        item {
            OutlinedTextField(
                code,
                { code = it },
                label = { Text("Pairing code") },
                singleLine = true,
                visualTransformation = PasswordVisualTransformation(),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        item {
            // S-A5: tap the box, type (Japanese too): what the keyboard sends is listed under it and in logcat.
            Text("Soft keyboard test (S-A5): tap the box and type", style = MaterialTheme.typography.labelLarge)
            AndroidView(
                modifier = Modifier.fillMaxWidth().height(48.dp).border(BorderStroke(1.dp, MaterialTheme.colorScheme.outline)),
                factory = { context -> RemoteTextInputView(context, model::imeEvent) },
            )
            model.imeEvents.forEach { Text(it, style = MaterialTheme.typography.bodySmall) }
        }
        item {
            // S-A6: press the controller's buttons, move its sticks and triggers: what arrives is listed.
            Text("Controller test (S-A6): press buttons, move sticks and triggers", style = MaterialTheme.typography.labelLarge)
            if (model.padDevices.isEmpty()) Text("No controller found.", style = MaterialTheme.typography.bodySmall)
            model.padDevices.forEach { Text(it, style = MaterialTheme.typography.bodySmall) }
            model.padEvents.forEach { Text(it, style = MaterialTheme.typography.bodySmall) }
        }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(
                    onClick = { onConnect(host.trim(), port.toIntOrNull() ?: 47800, code.trim()) },
                    enabled = host.isNotBlank() && code.isNotBlank(),
                ) { Text("Connect") }
                OutlinedButton(onClick = { model.disconnectAll() }, enabled = snapshot != null) { Text("Disconnect") }
            }
        }
        if (snapshot == null) {
            item { Text("Not connected.") }
        } else {
            item { StatusBlock(snapshot) }
            item { HorizontalDivider() }
            items(snapshot.windows.filter { it.isListed }, key = { it.windowId.toString() }) { window ->
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.fillMaxWidth().padding(vertical = 2.dp),
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            window.appName + if (window.isMinimized) " (minimized)" else "",
                            style = MaterialTheme.typography.bodyMedium,
                        )
                        Text("#${window.windowId}  ${window.title}", style = MaterialTheme.typography.bodySmall)
                    }
                    OutlinedButton(onClick = { model.openWindow(window.windowId) }) { Text("Open") }
                }
            }
        }
    }
    }
}

@Composable
private fun StatusBlock(snapshot: Snapshot) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text("State: ${describe(snapshot.state)}")
        if (snapshot.serverName.isNotEmpty()) {
            Text("Server: ${snapshot.serverName} (${snapshot.platform}), ${snapshot.windows.size} windows, ${snapshot.appCount} apps")
        }
        snapshot.clockOffsetMs?.let { Text("Clock offset: ${"%.1f".format(it)} ms") }
        snapshot.lastError?.let { Text("Error: $it", color = MaterialTheme.colorScheme.error) }
        VideoBlock(snapshot.video)
        val audio = snapshot.audio
        if (audio.format != null) {
            Text("Sound: ${audio.format}")
            Text("Output: ${audio.stream ?: "none"}")
            Text("Packets ${audio.packets}, lost ${audio.lostPackets}, queued ${"%.0f".format(audio.queuedMs)} ms, playing ${audio.isPlaying}, underruns ${audio.underruns}")
            audio.lastError?.let { Text("Sound error: $it", color = MaterialTheme.colorScheme.error) }
        }
        val decoder = snapshot.decoder
        if (decoder.queued > 0uL || decoder.decoderName != null) {
            Text("Decoder: ${decoder.decoderName ?: "-"}, rendered ${decoder.rendered}/${decoder.queued}, resets ${decoder.resets}, key requests ${decoder.keyFrameRequests}")
            Text("Decode: ${"%.1f".format(decoder.averageDecodeMs)} ms avg, ${"%.1f".format(decoder.maxDecodeMs)} ms max")
            decoder.lastError?.let { Text("Decoder error: $it", color = MaterialTheme.colorScheme.error) }
        }
    }
}

@Composable
private fun VideoBlock(video: VideoSummary) {
    val stream = video.stream ?: return
    val seconds = video.elapsedMs.toDouble() / 1000.0 // u64 arrives as ULong
    val rate = if (seconds > 0) video.frames.toDouble() / seconds else 0.0
    val megabits = if (seconds > 0) video.bytes.toDouble() * 8 / 1e6 / seconds else 0.0
    Text("Stream: $stream")
    Text("Video: ${video.frames} frames (${video.keyFrames} key), ${"%.1f".format(rate)} fps, ${"%.2f".format(megabits)} Mbit/s")
}

internal fun describe(state: ConnectionState): String = when (state) {
    is ConnectionState.Connecting -> "connecting…"
    is ConnectionState.Connected -> "connected"
    is ConnectionState.Reconnecting -> "reconnecting (attempt ${state.attempt})"
    is ConnectionState.Failed -> "failed: ${state.reason}"
    is ConnectionState.Closed -> "closed"
}

/** S-A6: the controller panel alone, with no text field to take the focus (or the keyboard). */
@Composable
private fun PadScreen(model: ClientViewModel) {
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        item { Text("Controller test (S-A6)", style = MaterialTheme.typography.titleLarge) }
        item { Text("Press buttons, Start, Select, Home-less keys; move sticks, triggers, D-pad. Events are not passed on.") }
        if (model.padDevices.isEmpty()) item { Text("No controller found.") }
        items(model.padDevices) { Text(it, style = MaterialTheme.typography.bodySmall) }
        items(model.padEvents.reversed()) { Text(it, style = MaterialTheme.typography.bodyMedium) }
    }
}
