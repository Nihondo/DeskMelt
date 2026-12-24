package com.dmng.deskmelt.android

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.Log
import androidx.core.content.FileProvider
import uniffi.dm_android.ClipboardPayload
import uniffi.dm_android.RemoteNotificationItem
import java.io.ByteArrayOutputStream
import java.io.File

private const val TAG = "DeskMelt"

/**
 * The device's clipboard and the server's (A-33). Reading happens only when the user taps the stage's Paste button, and
 * writing when the server's clipboard changed while the app is in front (Android ignores a write from the background).
 * Text and a picture are carried: the picture goes through the app's [FileProvider], as a `content:` URI.
 */
class ClipboardBridge(private val context: Context) {
    private val manager: ClipboardManager? get() = context.getSystemService(ClipboardManager::class.java)

    /** What the device copied: its text and its first picture (as PNG), or null when the clipboard holds neither. */
    fun read(): ClipboardPayload? {
        val clip = manager?.primaryClip ?: return null
        var text: String? = null
        var png: ByteArray? = null
        for (index in 0 until clip.itemCount) {
            val item = clip.getItemAt(index)
            if (text == null) text = item.text?.toString()?.takeIf { it.isNotEmpty() }
            val uri = item.uri
            if (png == null && uri != null) {
                val type = context.contentResolver.getType(uri)
                if (type != null && type.startsWith("image/")) png = readImage(uri, type)
            }
        }
        if (text == null && png == null) return null
        return ClipboardPayload(text = text, png = png)
    }

    private fun readImage(uri: android.net.Uri, type: String): ByteArray? = try {
        val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
        when {
            bytes == null -> null
            type == "image/png" -> bytes
            // JPEG, WebP, HEIC … : the servers take PNG.
            else -> BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.let { bitmap ->
                ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
            }
        }
    } catch (error: Exception) {
        Log.w(TAG, "clipboard: the picture could not be read: $error")
        null
    }

    /** Makes the server's clipboard the device's. False when it could not be written (the app is not in front). */
    fun write(payload: ClipboardPayload): Boolean {
        val manager = manager ?: return false
        val clip = try {
            val png = payload.png
            val uri = png?.let { SharedFiles.write(context, "clipboard-${System.nanoTime()}.png", it) }
            when {
                payload.text != null -> ClipData.newPlainText("DeskMelt", payload.text).also { data ->
                    uri?.let { data.addItem(context.contentResolver, ClipData.Item(it)) }
                }
                uri != null -> ClipData.newUri(context.contentResolver, "DeskMelt", uri)
                else -> return false
            }
        } catch (error: Exception) {
            Log.w(TAG, "clipboard: could not prepare the server's clipboard: $error")
            return false
        }
        return try {
            manager.setPrimaryClip(clip)
            true
        } catch (error: Exception) {
            Log.w(TAG, "clipboard: could not write the server's clipboard: $error")
            false
        }
    }
}

/** The cache's `shared` folder, whose files other apps may read through the [FileProvider] (`res/xml/file_paths.xml`). */
object SharedFiles {
    private const val FOLDER = "shared"
    private const val KEEP = 4

    fun authority(context: Context) = "${context.packageName}.files"

    /** Writes the file, forgets the oldest ones beyond the last few, and gives the URI to hand out. */
    fun write(context: Context, name: String, bytes: ByteArray): android.net.Uri {
        val folder = File(context.cacheDir, FOLDER).apply { mkdirs() }
        val file = File(folder, name)
        file.writeBytes(bytes)
        folder.listFiles()?.sortedByDescending { it.lastModified() }?.drop(KEEP)?.forEach { it.delete() }
        return FileProvider.getUriForFile(context, authority(context), file)
    }
}

/**
 * The server's notifications as Android notifications (A-33), one channel per server (the user can silence one server and
 * not another). Tapping one opens [MainActivity] with the server and the notification: the server then presses it or
 * brings the app forward, and the window it answers with is shown.
 */
class RemoteNotifier(private val context: Context) {
    private val manager: NotificationManager? get() = context.getSystemService(NotificationManager::class.java)

    fun canPost(): Boolean =
        context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    /** False when nothing was shown: the permission is not given, or the system refused. */
    fun post(serverId: String, item: RemoteNotificationItem): Boolean {
        val manager = manager ?: return false
        if (!canPost()) return false
        val channelId = "server:$serverId"
        val serverName = item.serverName.ifEmpty { serverId }
        // Creating a channel again only renames it (the server may have been renamed).
        manager.createNotificationChannel(NotificationChannel(channelId, serverName, NotificationManager.IMPORTANCE_DEFAULT))
        val notificationId = notificationId(serverId, item.id)
        val open = Intent(context, MainActivity::class.java)
            .setAction(ACTION_OPEN_NOTIFICATION)
            .setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            .putExtra(EXTRA_SERVER_ID, serverId)
            .putExtra(EXTRA_NOTIFICATION_ID, item.id.toLong())
            .putExtra(EXTRA_APP_ID, item.appId)
            .putExtra(EXTRA_TOKEN, token(context))
        val tap = PendingIntent.getActivity(context, notificationId, open, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val title = item.title.ifEmpty { item.appName }
        val builder = Notification.Builder(context, channelId)
            .setSmallIcon(R.drawable.ic_stat_deskmelt)
            .setContentTitle(title)
            .setContentText(item.body)
            .setStyle(Notification.BigTextStyle().bigText(item.body))
            // "App — server", as the iPad's switcher shows it.
            .setSubText(listOf(item.appName, serverName).filter { it.isNotEmpty() }.joinToString(" — "))
            .setContentIntent(tap)
            .setAutoCancel(true)
            .setCategory(Notification.CATEGORY_MESSAGE)
        item.iconPng?.let { png -> BitmapFactory.decodeByteArray(png, 0, png.size)?.let { builder.setLargeIcon(it) } }
        return try {
            manager.notify(notificationId, builder.build())
            true
        } catch (error: SecurityException) {
            Log.w(TAG, "notification: not shown: $error")
            false
        }
    }

    companion object {
        const val ACTION_OPEN_NOTIFICATION = "com.dmng.deskmelt.android.OPEN_NOTIFICATION"
        const val EXTRA_SERVER_ID = "serverId"
        const val EXTRA_NOTIFICATION_ID = "notificationId"
        const val EXTRA_APP_ID = "appId"
        private const val EXTRA_TOKEN = "token"

        /**
         * The activity is exported, so another app could send it a tap: only an intent that carries this token (a random
         * value kept in the app's own preferences, put in the notifications' intents) is taken as a tap.
         */
        private fun token(context: Context): String {
            val preferences = context.getSharedPreferences("notifications", Context.MODE_PRIVATE)
            return preferences.getString("token", null) ?: java.util.UUID.randomUUID().toString().also {
                preferences.edit().putString("token", it).apply()
            }
        }

        fun isOwnTap(context: Context, intent: Intent): Boolean =
            intent.action == ACTION_OPEN_NOTIFICATION && intent.getStringExtra(EXTRA_TOKEN) == token(context)

        /** One id per server and notification: the same notification shown again replaces itself. */
        fun notificationId(serverId: String, id: UInt): Int = serverId.hashCode() * 31 + id.toInt()
    }
}
