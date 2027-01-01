package com.dmng.deskmelt.android

import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.os.Build
import android.os.SystemClock
import android.os.Bundle
import android.os.LocaleList
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import uniffi.dm_android.SavedServerEntry
import uniffi.dm_android.ServerLibrary
import uniffi.dm_android.SettingsStore
import uniffi.dm_android.parsePairingLink

/**
 * The only activity. It owns the saved servers (the Keystore vault and [ServerLibrary]) and routes screens through
 * [ClientViewModel.screen]; the stage covers them while a window is open.
 *
 * A launch can carry `host`, `port` and `code` (and `open`, a window id or part of an app name whose first window is
 * then opened; `hevc` = 0 to tell the server the device cannot decode HEVC; `audio` = 0 for no sound, `all` for all of
 * the computer's sound; `screen` = `probe` or `pad` for the developer screens) as string extras (`adb shell am start ...
 * --es host H --es code C`) and then connects at once, so that a test run needs no typing on the device. The activity
 * is exported, so any app could send such an intent and make the client connect to a host of its choosing: the extras
 * are honoured only in a debuggable build, and what they carry is never saved.
 *
 * A `deskmelt://pair?...` link (a server's QR code) is the one input a release build takes from outside; it only
 * opens a dialog, and nothing is connected or saved until the user agrees.
 */
class MainActivity : ComponentActivity() {
    private val model: ClientViewModel by viewModels()

    /** True only in a debuggable build (a release build ignores the launch extras). */
    private val honoursLaunchExtras: Boolean
        get() = applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0

    /** `--es screen pad`: only the controller panel, and controller events are not passed on to the system (S-A6). */
    private val isPadScreen: Boolean
        get() = launchExtra("screen") == "pad"

    /** Asks for the permission to show notifications (A-33); nothing else depends on the answer. */
    private val notificationPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    /** The documents to send (A-34): the system's picker; the answer goes to the window it was opened for. */
    private val filePicker = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        model.isSystemPickerOpen = false
        model.sendPickedFiles(uris)
    }

    /** Where to save a window picture. */
    private val pictureSaver = registerForActivityResult(ActivityResultContracts.CreateDocument("image/png")) { uri ->
        model.isSystemPickerOpen = false
        uri?.let { model.writePicture(it) }
    }

    private fun launchExtra(name: String): String? = if (honoursLaunchExtras) intent.getStringExtra(name) else null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // The app gets the insets (the bars, the cutout, the software keyboard) and places itself: the stage ignores the
        // keyboard's, the other screens keep clear of it.
        androidx.core.view.WindowCompat.setDecorFitsSystemWindows(window, false)
        model.logsKeyTimings = honoursLaunchExtras
        // G-89: a debuggable build may record the stage's hardware keys while a test's trigger file asks for it (never by default).
        if (honoursLaunchExtras) {
            uniffi.dm_android.allowKeyRecording(filesDir.path)
            model.recordsKeys = true
        }
        if (model.library == null) {
            model.library = ServerLibrary(filesDir.path, KeystorePairingCodeVault(this))
        }
        if (model.settingsStore == null) {
            // A phone or a handheld (under 600 dp) keeps the windows' own size until the user chooses, as the iPhone does.
            model.settingsStore = SettingsStore.forDevice(filesDir.path, resources.configuration.smallestScreenWidthDp < 600)
            model.dataDirectory = filesDir.path
            model.loadSettings()
        }
        model.refreshServers()
        model.clipboard = ClipboardBridge(applicationContext)
        model.notifier = RemoteNotifier(applicationContext)
        model.appContext = applicationContext
        model.openFilePicker = {
            model.isSystemPickerOpen = true
            filePicker.launch(arrayOf("*/*"))
        }
        model.openPictureSaver = { name ->
            model.isSystemPickerOpen = true
            pictureSaver.launch(name)
        }
        model.canUsePictureInPicture = packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)
        model.enterPictureInPicture = { startPictureInPicture() }
        model.requestNotificationPermission = { notificationPermission.launch(android.Manifest.permission.POST_NOTIFICATIONS) }

        val preferences = getSharedPreferences("probe", Context.MODE_PRIVATE)
        val defaults = ProbeDefaults(
            host = launchExtra("host") ?: preferences.getString("host", "") ?: "",
            port = launchExtra("port") ?: preferences.getString("port", "47800") ?: "47800",
            code = launchExtra("code") ?: "",
        )
        if (savedInstanceState == null) {
            // The tutorial at launch (A-53), before "Identify Keyboard". A start with launch extras is a test's: `--es welcome off`
            // or any `screen` / `host` extra asks for none (the iPad's `-DMNoWelcome`).
            model.offerWelcomeAtLaunch(
                isSuppressed = launchExtra("welcome") == "off" || launchExtra("screen") != null || launchExtra("host") != null,
            )
            if (launchExtra("screen") == "probe") model.screen = AppScreen.Probe
            // A-35's measurement: how many decoders run at once (debug builds only; the result is in logcat).
            // `--es screen scan` opens the QR camera at once (A-36; debug builds only).
            if (launchExtra("screen") == "scan") model.isScanningQr = true
            if (launchExtra("screen") == "codecprobe") Thread { CodecProbe.run() }.start()
            TouchMode.fromDebugName(launchExtra("touch"))?.let { model.defaultTouchMode = it }
            if (launchExtra("size") == "keep") model.setWindowSizeMode(true, persist = false)
            model.debugZoom = launchExtra("zoom")?.toDoubleOrNull()
            launchExtra("keyburst")?.split(",")?.let { parts ->
                val count = parts.firstOrNull()?.toIntOrNull() ?: return@let
                model.debugKeyBurst = count to (parts.getOrNull(1)?.toLongOrNull() ?: 30L)
            }
            model.openWhenListed(launchExtra("open"))
            if (launchExtra("host") != null && defaults.host.isNotBlank() && defaults.code.isNotBlank()) {
                connect(defaults.host, defaults.port.toIntOrNull() ?: 47800, defaults.code, isFromUser = false)
            }
            handlePairingLink(intent)
            handleNotificationTap(intent)
            runDebugCommands()
        }
        setContent {
            DeskMeltTheme {
                // Asked once: the camera service is a Binder call, not one for every recomposition.
                val canScanQr = remember { hasCamera(this@MainActivity) }
                // A remote desktop is watched without touching the screen: do not let the device sleep while viewing a window.
                val isOnStage = model.isOnStage
                LaunchedEffect(isOnStage) {
                    if (isOnStage) {
                        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                    } else {
                        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                    }
                }
                // Picture in Picture (A-79): its shape and where it starts from, and whether leaving the app starts it. Without the
                // device's feature there is nothing to tell.
                val watched = model.watchedPicture
                val startsOnLeave = model.canStartPictureInPicture && model.settings?.startsPictureInPictureOnLeave == true
                LaunchedEffect(watched, startsOnLeave) {
                    if (model.canUsePictureInPicture) {
                        setPictureInPictureParams(pictureInPictureParams(watched ?: WatchedPicture(16.0, 9.0, null), startsOnLeave))
                    }
                }
                // The stage stays where it is in the composition: made again, its surface would be black for a moment.
                val isInPictureInPicture = model.isInPictureInPicture
                // The stage ignores the software keyboard (a fitted window is never resized for it): it moves the video up.
                val insets = if (isInPictureInPicture) {
                    Modifier
                } else if (isOnStage) {
                    Modifier.windowInsetsPadding(WindowInsets.systemBars.union(WindowInsets.displayCutout))
                } else {
                    Modifier.safeDrawingPadding()
                }
                Surface(modifier = Modifier.fillMaxSize().then(insets), color = MaterialTheme.colorScheme.background) {
                    // A-48: the Esc key of a hardware keyboard reaches here as a Back too (HyperOS); it was sent to the remote window.
                    BackHandler(enabled = isOnStage) {
                        val isFromEscape = model.escapeBackGuard.isBackFromEscape(SystemClock.uptimeMillis())
                        android.util.Log.i("DeskMelt", "A-48: the stage's Back, from a hardware Esc: $isFromEscape")
                        if (!isFromEscape) if (model.controlsServerId != null) model.leaveControlsOnly() else model.leaveStage()
                    }
                    BackHandler(enabled = !isOnStage && model.screen != AppScreen.Servers) {
                        when (model.screen) {
                            AppScreen.Server -> model.leaveToList()
                            AppScreen.Settings -> model.closeSettings()
                            else -> model.screen = AppScreen.Servers
                        }
                    }
                    if (model.controlsServerId != null) {
                        ControlsOnlyScreen(model)
                    } else if (isOnStage) {
                        StageScreen(model)
                    } else if (isInPictureInPicture) {
                        PictureInPictureClosed()
                    } else {
                        when (model.screen) {
                            AppScreen.Servers, AppScreen.Server -> ServersHome(
                                model,
                                onAdd = {
                                    model.addServerHost = ""
                                    model.addServerPort = 47800
                                    model.screen = AppScreen.AddServer
                                },
                                onConnect = { server -> connectToSaved(server) },
                            )
                            AppScreen.AddServer -> NarrowForm { AddServerScreen(
                                prefillHost = model.addServerHost,
                                prefillPort = model.addServerPort,
                                hasSavedCode = { host, port -> model.savedServers.any { it.host == host && it.port.toInt() == port && it.hasCode } },
                                onSubmit = { host, port, code ->
                                    // A saved server's code need not be typed again.
                                    val usable = code.ifEmpty { model.library?.pairingCode(host, port.toUShort()).orEmpty() }
                                    if (usable.isNotEmpty()) connect(host, port, usable, isFromUser = false)
                                },
                                onCancel = { model.screen = AppScreen.Servers },
                                // No camera, no QR button (CameraX fails to start on such a device).
                                onScan = if (canScanQr) {
                                    { model.isScanningQr = true }
                                } else {
                                    null
                                },
                            ) }
                            AppScreen.Settings -> NarrowForm { SettingsScreen(model, onBack = { model.closeSettings() }) }
                            AppScreen.Probe -> ProbeScreen(
                                model,
                                defaults,
                                padScreen = isPadScreen,
                                onConnect = { host, port, code -> connect(host, port, code, isFromUser = true) },
                            )
                        }
                    }
                    // What came up meanwhile waits until the app has the screen again.
                    if (isInPictureInPicture) return@Surface
                    if (model.isSettingsOverStage && isOnStage) StageSettingsDialog(model)
                    if (model.isAppControlsOpen && model.stageWindowId != null) {
                        AppControlsSheet(model, onDismiss = { model.isAppControlsOpen = false })
                    }
                    // The camera over everything: a pairing QR code connects at once (the user scanned it on purpose).
                    if (model.isScanningQr) {
                        QrScanScreen(
                            onLink = { link ->
                                model.isScanningQr = false
                                connect(link.host, link.port.toInt(), link.code, isFromUser = false)
                            },
                            onCancel = { model.isScanningQr = false },
                        )
                    }
                    model.picture?.let { picture ->
                        WindowPictureDialog(model, picture, onSave = { model.savePicture() }, onDismiss = { model.picture = null })
                    }
                    if (model.isWelcomeShown) {
                        WelcomeDialog(
                            showsAgainAtLaunch = model.settings?.showsWelcomeOnLaunch ?: true,
                            onAddServer = {
                                model.leaveStage()
                                model.addServerHost = ""
                                model.addServerPort = 47800
                                model.screen = AppScreen.AddServer
                            },
                            onClose = { showsAgain -> model.closeWelcome(showsAgain) },
                        )
                    }
                    if (model.isShortcutSheetShown) ShortcutSheet(onDismiss = { model.isShortcutSheetShown = false })
                    model.widgetPickerServerId?.let { serverId -> WidgetPicker(model, serverId) }
                    model.keyboardIdentification?.let { request -> KeyboardIdentificationDialog(model, request) }
                    model.fileFailure?.let { (title, reason) ->
                        FileFailureDialog(title, reason, onDismiss = { model.fileFailure = null })
                    }
                    model.pendingPairingLink?.let { link ->
                        PairingLinkDialog(
                            link,
                            onConfirm = {
                                model.pendingPairingLink = null
                                connect(link.host, link.port.toInt(), link.code, isFromUser = false)
                            },
                            onDismiss = { model.pendingPairingLink = null },
                        )
                    }
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        runDebugCommands()
        handlePairingLink(intent)
        handleNotificationTap(intent)
    }

    /** A file of the app's own files folder by plain name: a name with a path in it (`..`, `/`) is refused (debug hooks only). */
    private fun ownFile(name: String): java.io.File? {
        val file = java.io.File(filesDir, name)
        val isInside = file.canonicalFile.parentFile == filesDir.canonicalFile
        return file.takeIf { isInside && !name.contains('/') && name != ".." }
    }

    /**
     * Debug builds only (`am start -n .../.MainActivity --es clipset TEXT | --es clippng FILE | --es clipdump 1`): puts text or a
     * PNG (a file of the app's files folder) on the device's clipboard, or logs what the clipboard holds (tag `DeskMelt`, lines
     * that start with `clipboard dump:`), so that an automated check can drive the clipboard without a keyboard. A release
     * build ignores them.
     */
    private fun runDebugCommands() {
        launchExtra("clipset")?.let { text ->
            val ok = model.clipboard?.write(uniffi.dm_android.ClipboardPayload(text = text, png = null))
            android.util.Log.i("DeskMelt", "clipboard set: text=${text.length} chars ok=$ok")
        }
        launchExtra("clippng")?.let { name ->
            val png = ownFile(name)?.takeIf { it.isFile }?.readBytes()
            val ok = png?.let { model.clipboard?.write(uniffi.dm_android.ClipboardPayload(text = null, png = it)) }
            android.util.Log.i("DeskMelt", "clipboard set: png=${png?.size} bytes ok=$ok")
        }
        // `--es notify "title|body"`: posts a notification as if the connected server had sent it (its id is 777), to check the
        // channel, the permission and the tap without a server that can produce one.
        launchExtra("notify")?.let { spec ->
            val (title, body) = spec.split('|', limit = 2).let { it[0] to it.getOrElse(1) { "" } }
            val serverId = model.connections.keys.firstOrNull()
            val item = uniffi.dm_android.RemoteNotificationItem(
                id = 777u, appId = null, appName = "DM Probe", title = title, body = body,
                serverName = serverId.orEmpty(), iconPng = null,
            )
            val ok = serverId?.let { model.notifier?.post(it, item) }
            android.util.Log.i("DeskMelt", "notify probe: server=$serverId posted=$ok")
        }
        launchExtra("qrdecode")?.let { name -> ownFile(name)?.let { decodeQrPicture(it) } }
        if (launchExtra("clipdump") != null) {
            // The focus comes after the activity is resumed: read on the next turn of the message loop.
            window.decorView.postDelayed({
                val content = model.clipboard?.read()
                android.util.Log.i("DeskMelt", "clipboard dump: text=${content?.text} png=${content?.png?.size}")
            }, 500)
        }
    }

    /** A tap on a notification of a server: the server is asked to open it, after connecting when the app was gone. */
    private fun handleNotificationTap(intent: Intent) {
        if (!RemoteNotifier.isOwnTap(this, intent)) return
        val serverId = intent.getStringExtra(RemoteNotifier.EXTRA_SERVER_ID) ?: return
        val id = intent.getLongExtra(RemoteNotifier.EXTRA_NOTIFICATION_ID, -1L).takeIf { it in 0..UInt.MAX_VALUE.toLong() } ?: return
        // A tap is handled once: the intent stays with the activity (a rotation would send it again).
        intent.action = null
        if (model.openNotification(serverId, id.toUInt(), intent.getStringExtra(RemoteNotifier.EXTRA_APP_ID))) return
        // Not connected: only a saved server is connected to, with the code kept in the Keystore.
        model.refreshServers()
        model.savedServers.firstOrNull { it.id == serverId }?.let { connectToSaved(it) }
    }

    /** A pairing link only asks: the dialog shows where it points, and the code stays unseen until the user agrees. */
    private fun handlePairingLink(intent: Intent) {
        if (intent.action != Intent.ACTION_VIEW) return
        val link = intent.dataString?.let { parsePairingLink(it) } ?: return
        model.pendingPairingLink = link
    }

    /** The menu's "Picture in Picture". It does not start when the user turned it off for the app in the system's settings. */
    private fun startPictureInPicture() {
        val picture = model.watchedPicture
        if (!model.canStartPictureInPicture || picture == null) return
        val startsOnLeave = model.settings?.startsPictureInPictureOnLeave == true
        val hasStarted = enterPictureInPictureMode(pictureInPictureParams(picture, startsOnLeave))
        android.util.Log.i("DeskMelt", "picture in picture: started=$hasStarted")
    }

    override fun onPictureInPictureModeChanged(isInPictureInPictureMode: Boolean, newConfig: Configuration) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        model.pictureInPictureChanged(isInPictureInPictureMode)
    }

    override fun onStart() {
        super.onStart()
        model.onForeground()
    }

    override fun onStop() {
        super.onStop()
        model.onBackground()
    }

    /** Controllers coming and going while the app runs: the list is read again, and one that goes lets go of what it held. */
    private val inputDeviceListener = object : android.hardware.input.InputManager.InputDeviceListener {
        override fun onInputDeviceAdded(deviceId: Int) {
            model.refreshPadDevices()
            model.refreshKeyboards()
        }
        override fun onInputDeviceRemoved(deviceId: Int) {
            model.padDeviceRemoved(deviceId)
            model.refreshPadDevices()
            model.refreshKeyboards()
        }
        override fun onInputDeviceChanged(deviceId: Int) {
            model.refreshPadDevices()
            model.refreshKeyboards()
        }
    }

    override fun onResume() {
        super.onResume()
        model.refreshPadDevices()
        model.refreshKeyboards()
        getSystemService(android.hardware.input.InputManager::class.java)
            ?.registerInputDeviceListener(inputDeviceListener, android.os.Handler(android.os.Looper.getMainLooper()))
    }

    override fun onPause() {
        getSystemService(android.hardware.input.InputManager::class.java)?.unregisterInputDeviceListener(inputDeviceListener)
        super.onPause()
    }

    /** A key of a keyboard: a physical one, or one injected without a device (`adb shell input keyevent`); not the soft keyboard's. */
    private fun isFromHardwareOrInjectedKeyboard(event: KeyEvent): Boolean =
        event.flags and KeyEvent.FLAG_SOFT_KEYBOARD == 0 &&
            event.source and InputDevice.SOURCE_KEYBOARD == InputDevice.SOURCE_KEYBOARD

    /**
     * Debuggable builds only (A-28: a Windows key that does not arrive): that a modifier key, or a key with ⌘ ⌃ ⌥ held, reached
     * the activity, and which way it will go. Only modifier keys are named: what is typed (a password too) never reaches
     * logcat, so a letter pressed with a modifier is logged as "other".
     */
    private fun logChordKey(event: KeyEvent, isController: Boolean, isOnStage: Boolean) {
        val modifierKeys = setOf(
            KeyEvent.KEYCODE_META_LEFT, KeyEvent.KEYCODE_META_RIGHT, KeyEvent.KEYCODE_CTRL_LEFT, KeyEvent.KEYCODE_CTRL_RIGHT,
            KeyEvent.KEYCODE_ALT_LEFT, KeyEvent.KEYCODE_ALT_RIGHT, KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.KEYCODE_SHIFT_RIGHT,
        )
        val isModifierKey = event.keyCode in modifierKeys
        val chordBits = KeyEvent.META_META_ON or KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON
        if (!isModifierKey && event.metaState and chordBits == 0) return
        val name = if (isModifierKey) KeyEvent.keyCodeToString(event.keyCode).removePrefix("KEYCODE_") else "other"
        val scan = if (isModifierKey) event.scanCode.toString() else "-"
        android.util.Log.i(
            "DeskMelt",
            "activity key ${if (event.action == KeyEvent.ACTION_DOWN) "down" else "up"} $name scan=$scan " +
                "meta=0x${event.metaState.toString(16)} source=0x${event.source.toString(16)} device=${event.deviceId} " +
                "flags=0x${event.flags.toString(16)} controller=$isController stage=$isOnStage " +
                "hardware=${isFromHardwareOrInjectedKeyboard(event)}",
        )
    }

    // S-A6: controller events are reported, then handled as usual.
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val isController = model.gamepadProbe.key(event)
        val isOnStage = model.isOnStage
        if (honoursLaunchExtras) logChordKey(event, isController, isOnStage)
        // "Identify Keyboard" comes up at a keyboard's first key, not when it is attached (A-63). The key goes on as usual.
        if (!isController && isFromHardwareOrInjectedKeyboard(event)) model.noteKeyboardKey(event)
        // On the stage a controller button is the remote pad's button (a server with a virtual controller).
        // Behind the server's widgets a button press is not sent; its release is, so that no button stays down (A-67).
        val isPadPressKept = model.widgetOverlayServerId != null && event.action == KeyEvent.ACTION_DOWN
        if (isController && isOnStage && event.repeatCount == 0 && !isPadPressKept) {
            model.padKey(event.deviceId, event.keyCode, event.action == KeyEvent.ACTION_DOWN)
        }
        // The server's widgets are over the stage: Esc closes them and no key reaches the remote window (A-66). Back goes on
        // to their BackHandler.
        if (!isController && model.widgetOverlayServerId != null && event.keyCode != KeyEvent.KEYCODE_BACK) {
            if (isOnStage && isFromHardwareOrInjectedKeyboard(event)) {
                // As a key the stage's view saw first (review aab214b..ccfcede, agy R3 / Codex R1): a press made here is kept
                // with its repeats and release once they close, and the release of a key held from before still goes.
                model.hardwareKey(event, isAfterIme = true)
            } else if (event.keyCode == KeyEvent.KEYCODE_ESCAPE && event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
                model.closeWidgets()
            }
            return true
        }
        // A keyboard attached to the device: its keys go to the remote window as Mac key codes.
        if (!isController && isOnStage && isFromHardwareOrInjectedKeyboard(event) && model.hardwareKey(event, isAfterIme = true)) return true
        // The system turns one button into more than one key (A also sends DPAD_CENTER, B also BACK): on the pad screen
        // and the stage none of them is acted on.
        if (isController && (isPadScreen || isOnStage)) return true
        return super.dispatchKeyEvent(event)
    }

    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
        model.gamepadProbe.motion(event)
        val isJoystick = event.source and InputDevice.SOURCE_JOYSTICK == InputDevice.SOURCE_JOYSTICK
        // Behind the server's widgets the sticks, the hat (the D-pad) and the triggers are not sent (Codex R3, agy R5):
        // `showWidgets` let them go, and the next movement after the widgets close sends them again.
        if (isJoystick && model.widgetOverlayServerId != null && model.isOnStage) return true
        if (isJoystick && event.action == MotionEvent.ACTION_MOVE && model.isOnStage) {
            fun axis(vararg axes: Int) = axes.maxByOrNull { kotlin.math.abs(event.getAxisValue(it)) }?.let { event.getAxisValue(it) } ?: 0f
            model.padMotion(
                event.deviceId,
                leftX = event.getAxisValue(MotionEvent.AXIS_X),
                leftY = event.getAxisValue(MotionEvent.AXIS_Y),
                rightX = event.getAxisValue(MotionEvent.AXIS_Z),
                rightY = event.getAxisValue(MotionEvent.AXIS_RZ),
                hatX = event.getAxisValue(MotionEvent.AXIS_HAT_X),
                hatY = event.getAxisValue(MotionEvent.AXIS_HAT_Y),
                // A controller reports a trigger as BRAKE/GAS or as LTRIGGER/RTRIGGER.
                left = axis(MotionEvent.AXIS_BRAKE, MotionEvent.AXIS_LTRIGGER),
                right = axis(MotionEvent.AXIS_GAS, MotionEvent.AXIS_RTRIGGER),
            )
            return true
        }
        return super.dispatchGenericMotionEvent(event)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        // An "up" may not arrive when the focus goes: let go of everything.
        if (!hasFocus) model.resetPad()
        // Android takes a clipboard write only from the app that has the focus (A-33).
        model.hasWindowFocus = hasFocus
        if (hasFocus) model.writePendingClipboard()
    }

    /** Tapping a saved server: its screen when it is connected still, else connect with the code kept in the Keystore. */
    private fun connectToSaved(server: SavedServerEntry) {
        if (model.isConnectedTo(server.id)) {
            model.viewServer(server.id)
            return
        }
        val code = model.library?.pairingCode(server.host, server.port)
        if (code == null) {
            // The code could not be read: type it again.
            model.addServerHost = server.host
            model.addServerPort = server.port.toInt()
            model.screen = AppScreen.AddServer
        } else {
            connect(server.host, server.port.toInt(), code, isFromUser = false)
        }
    }

    private fun connect(host: String, port: Int, code: String, isFromUser: Boolean) {
        if (isFromUser) {
            // The developer screen remembers what was typed there; a launch intent's host is not remembered.
            getSharedPreferences("probe", Context.MODE_PRIVATE).edit()
                .putString("host", host)
                .putString("port", port.toString())
                .apply()
        }
        if (model.screen != AppScreen.Probe) model.screen = AppScreen.Server
        model.connect(
            host = host,
            port = port,
            code = code,
            deviceName = Build.MODEL,
            displayScale = resources.displayMetrics.density.toDouble(),
            // Rust picks the first of these it has sentences for (`Language::choosing`), as the Windows client does.
            preferredLanguages = LocaleList.getDefault().toLanguageTags().split(",").filter { it.isNotEmpty() },
            usesHevc = launchExtra("hevc") != "0",
            audio = launchExtra("audio"),
        )
    }
}
