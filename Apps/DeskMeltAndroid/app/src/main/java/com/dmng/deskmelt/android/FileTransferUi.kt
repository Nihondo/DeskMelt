package com.dmng.deskmelt.android

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.clickable
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import uniffi.dm_android.TransferItem
import uniffi.dm_android.TransferState
import uniffi.dm_android.TransferSummary
import uniffi.dm_android.pictureFileStem
import java.io.File
import java.time.LocalDateTime
import java.util.UUID

private const val TAG = "DeskMelt"

/** The folders of files picked to be sent are kept this long (the transfer reads them while it runs). */
private const val OUTGOING_KEEP_MILLIS = 24L * 60 * 60 * 1000

/**
 * The files the user picked to send (A-34). A picked document is a `content:` URI, not a path, and the transfer reads paths,
 * so each is copied into a folder of its own under the app's cache; old folders go the next time files are picked.
 */
object OutgoingFiles {
    /** The paths of the copies, in the order picked; a document that cannot be read is left out. Not on the UI thread. */
    fun stage(context: Context, uris: List<Uri>): List<String> {
        val root = File(context.cacheDir, "outgoing").apply { mkdirs() }
        val limit = System.currentTimeMillis() - OUTGOING_KEEP_MILLIS
        root.listFiles()?.filter { it.lastModified() < limit }?.forEach { it.deleteRecursively() }
        val batch = File(root, UUID.randomUUID().toString()).apply { mkdirs() }
        val used = mutableSetOf<String>()
        return uris.mapNotNull { uri ->
            try {
                val target = File(batch, uniqueName(displayName(context.contentResolver, uri), used))
                context.contentResolver.openInputStream(uri)?.use { input -> target.outputStream().use { input.copyTo(it) } } ?: return@mapNotNull null
                target.path
            } catch (error: Exception) {
                android.util.Log.w(TAG, "files: could not copy a picked document: $error")
                null
            }
        }
    }

    private fun displayName(resolver: ContentResolver, uri: Uri): String {
        val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) cursor.getString(0) else null
        } ?: uri.lastPathSegment
        // A name that could climb out of the folder is only a name.
        return name.orEmpty().replace('/', '_').replace('\\', '_').trim().ifEmpty { "file" }
    }

    /** Two documents of one name get different copies (`a.txt`, `a 2.txt`). */
    private fun uniqueName(name: String, used: MutableSet<String>): String {
        var candidate = name
        var number = 1
        val dot = name.lastIndexOf('.').takeIf { it > 0 }
        while (!used.add(candidate)) {
            number += 1
            candidate = if (dot == null) "$name $number" else "${name.substring(0, dot)} $number${name.substring(dot)}"
        }
        return candidate
    }
}

/** A window picture that arrived: the server's PNG as it is, for saving and sharing, and a small preview. */
class WindowPictureData(val name: String, val png: ByteArray, val width: Int, val height: Int, val preview: Bitmap?) {
    /** `DeskMelt <window> 2026-11-05 17.30.12.png`, as the desktop clients name the file. */
    val fileName: String = run {
        val now = LocalDateTime.now()
        pictureFileStem(name, listOf(now.year, now.monthValue, now.dayOfMonth, now.hour, now.minute, now.second).map { it.toUShort() }) + ".png"
    }

    companion object {
        fun from(name: String, png: ByteArray): WindowPictureData? {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(png, 0, png.size, bounds)
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
            // The preview is at most about 1600 px: decoding the full picture would take memory for nothing.
            var sample = 1
            while (bounds.outWidth / (sample * 2) >= 1600 || bounds.outHeight / (sample * 2) >= 1600) sample *= 2
            val preview = BitmapFactory.decodeByteArray(png, 0, png.size, BitmapFactory.Options().apply { inSampleSize = sample })
            return WindowPictureData(name, png, bounds.outWidth, bounds.outHeight, preview)
        }
    }
}

/** The transfers of this window on the stage: progress, how each ended, and a way to cancel, three rows and a summary of the
 *  rest (the iPad's `TransferListView`). A row that ended goes by itself after a few seconds (`dm_client_core::transfer_list`). */
@Composable
fun BoxScope.StageTransfers(model: ClientViewModel, windowId: UInt) {
    val items = model.snapshot?.transfers?.filter { it.windowId == windowId }.orEmpty()
    val summary = model.snapshot?.transferSummaries?.firstOrNull { it.windowId == windowId }
    if (items.isEmpty() && summary == null) return
    Column(
        modifier = Modifier.align(Alignment.BottomStart).padding(12.dp).widthIn(max = 320.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        items.forEach { TransferBadge(it, onCancel = { model.cancelTransfer(it.transferId) }) }
        if (summary != null) TransferSummaryRow(summary, onCancelAll = { summary.cancellable.forEach { model.cancelTransfer(it) } })
    }
}

@Composable
private fun TransferSummaryRow(summary: TransferSummary, onCancelAll: () -> Unit) {
    val count = summary.hiddenCount.toInt()
    Row(
        modifier = Modifier
            .background(MaterialTheme.colorScheme.surface.copy(alpha = 0.95f), BrandShapes.Medium)
            .padding(start = 12.dp, top = 8.dp, bottom = 8.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Text(
            pluralStringResource(R.plurals.transfers_more, count, count),
            modifier = Modifier.weight(1f),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (summary.cancellable.isNotEmpty()) {
            IconButton(onClick = onCancelAll, modifier = Modifier.size(40.dp)) {
                Icon(Icons.Filled.Cancel, contentDescription = stringResource(R.string.cancel_all))
            }
        }
    }
}

private fun TransferState.isFinished() = this != TransferState.QUEUED && this != TransferState.ACTIVE

@Composable
private fun TransferBadge(item: TransferItem, onCancel: () -> Unit) {
    val title = when (item.state) {
        TransferState.QUEUED -> stringResource(R.string.transfer_waiting, item.name)
        TransferState.ACTIVE -> stringResource(if (item.isSending) R.string.transfer_sending else R.string.transfer_receiving, item.name)
        TransferState.DROPPED -> stringResource(R.string.transfer_dropped, item.name)
        TransferState.SAVED -> stringResource(R.string.transfer_saved, item.name, item.detail)
        TransferState.RECEIVED -> stringResource(R.string.transfer_received, item.name)
        TransferState.FAILED -> stringResource(R.string.transfer_failed, item.name, item.detail)
        TransferState.CANCELLED -> stringResource(R.string.transfer_cancelled)
    }
    val isFinished = item.state.isFinished()
    Row(
        modifier = Modifier
            .background(MaterialTheme.colorScheme.surface.copy(alpha = 0.95f), BrandShapes.Medium)
            .padding(start = 12.dp, top = 8.dp, bottom = 8.dp, end = 4.dp)
            .semantics { contentDescription = title },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(title, style = MaterialTheme.typography.bodyMedium, maxLines = 3, color = if (item.state == TransferState.FAILED) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface)
            if (item.state == TransferState.ACTIVE) {
                val fraction = if (item.totalBytes == 0uL) 1f else (item.doneBytes.toDouble() / item.totalBytes.toDouble()).toFloat().coerceIn(0f, 1f)
                LinearProgressIndicator(progress = { fraction }, modifier = Modifier.fillMaxWidth())
            }
        }
        if (!isFinished && item.transferId != 0u) {
            IconButton(onClick = onCancel, modifier = Modifier.size(40.dp)) {
                Icon(Icons.Filled.Cancel, contentDescription = stringResource(R.string.cancel))
            }
        }
    }
}

/** Shown while a window picture is being taken: the server may take a moment (the iPad's overlay). */
@Composable
fun BoxScope.TakingPictureOverlay(onCancel: () -> Unit) {
    Column(
        modifier = Modifier.align(Alignment.Center).background(MaterialTheme.colorScheme.surface, BrandShapes.Card).padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        CircularProgressIndicator()
        Text(stringResource(R.string.taking_window_picture))
        TextButton(onClick = onCancel) { Text(stringResource(R.string.cancel)) }
    }
}

/** The picture that arrived: a preview and its size, with Save to Files… and Share…. */
@Composable
fun WindowPictureDialog(model: ClientViewModel, picture: WindowPictureData, onSave: () -> Unit, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.window_picture)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                picture.preview?.let {
                    Image(
                        bitmap = it.asImageBitmap(),
                        contentDescription = picture.name,
                        contentScale = ContentScale.Fit,
                        modifier = Modifier.fillMaxWidth().heightIn(max = 320.dp),
                    )
                }
                Text("${picture.width} × ${picture.height}", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    OutlinedButton(onClick = onSave) { Text(stringResource(R.string.save_to_files)) }
                    OutlinedButton(onClick = {
                        scope.launch {
                            // The PNG is written to the share folder: off the main thread, and a failure is told.
                            runCatching { withContext(Dispatchers.IO) { SharedFiles.write(context, picture.fileName, picture.png) } }
                                .onSuccess { uri -> share(context, picture, uri) }
                                .onFailure { error -> model.fileFailure = Pair(context.getString(R.string.picture_not_saved), error.localizedMessage.orEmpty()) }
                        }
                    }) { Text(stringResource(R.string.share)) }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.settings_close)) } },
    )
}

private fun share(context: Context, picture: WindowPictureData, uri: android.net.Uri) {
    val send = Intent(Intent.ACTION_SEND)
        .setType("image/png")
        .putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    send.clipData = android.content.ClipData.newRawUri(picture.fileName, uri)
    context.startActivity(Intent.createChooser(send, picture.fileName).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}

/** Why a picture or a save failed, as an alert. */
@Composable
fun FileFailureDialog(title: String, reason: String, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = { if (reason.isNotEmpty()) Text(reason) },
        confirmButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.ok)) } },
    )
}
