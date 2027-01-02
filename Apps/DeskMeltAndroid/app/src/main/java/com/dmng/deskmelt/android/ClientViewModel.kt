package com.dmng.deskmelt.android

import android.media.MediaCodecList
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import uniffi.dm_android.StageInput
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.withContext
import uniffi.dm_android.AndroidPad
import uniffi.dm_android.ClipboardPayload
import uniffi.dm_android.closeButtonClosesRemote
import uniffi.dm_android.ConnectionState
import uniffi.dm_android.DeviceSettings
import uniffi.dm_android.KeyLayout
import uniffi.dm_android.KeyboardIdentified
import uniffi.dm_android.MenuEntry
import uniffi.dm_android.MenuStep
import uniffi.dm_android.PairingLinkInfo
import uniffi.dm_android.PictureResult
import uniffi.dm_android.SavedServerEntry
import uniffi.dm_android.ServerLibrary
import uniffi.dm_android.Session
import uniffi.dm_android.forgetWidgetSelection
import uniffi.dm_android.paletteAppKey
import uniffi.dm_android.SessionConfig
import uniffi.dm_android.SessionListener
import uniffi.dm_android.SettingsStore
import uniffi.dm_android.Snapshot
import uniffi.dm_android.SoundMode

/**
 * The app's state (docs/plan/android-client-plan.md): which screen is shown, the saved servers, and the Rust [Session]
 * (owned here so that a rotation does not drop the connection), which is polled for a [Snapshot] (immediately when the listener says something changed, else every
 * 500 ms: the video counters change without any control message).
 */
/** The screens of the app. The stage is shown over any of them while [ClientViewModel.stageWindowId] is set. */
sealed interface AppScreen {
    data object Servers : AppScreen
    data object AddServer : AppScreen
    data object Server : AppScreen

    /** The settings (A-12). */
    data object Settings : AppScreen

    /** The developer screen of the spikes (`--es screen probe`). */
    data object Probe : AppScreen
}

/**
 * One server's connection (A-23): the Rust session, which is made on a background thread (null for a moment), and what it
 * last said. The bookkeeping that follows a session lives here, so that two servers can be connected at once.
 */
class ServerConnection(val serverId: String, val soundOverride: SoundMode? = null) {
    @Volatile
    var session: Session? = null
    var snapshot by mutableStateOf<Snapshot?>(null)

    /** The counts of windows the connection opened by itself and the server closed, as last looked at (null: not yet). */
    var seenAutoOpen: UInt? = null
    var seenClosed: UInt? = null

    /** The count of child windows that opened on a stage of their own (P-child-stage), as last looked at (null: not yet). */
    var seenStagedOpen: UInt? = null

    /** The counts of the server's clipboard changes, notifications and answers to a notification's tap, as last taken (A-33). */
    var seenClipboard: UInt = 0u
    var seenNotifications: UInt = 0u
    var seenNotificationOpened: UInt = 0u

    /**
     * The window a tapped notification asked for, or one the user's operation brought up on the server (G-100, A-64), whose
     * stream had not started yet: it goes on the stage when its stream starts, even over the window shown there. Only this
     * window ends the wait, so that of two such windows the later one is shown whichever stream starts first (review of
     * 88e8c73..c31532d, R7 / R5); a failed or closed connection ends it too.
     */
    var expectedNotificationWindow: UInt? = null

    /**
     * Open Entire Screen (M-21) asked for this entire screen: it is shown even when another window is on the stage. Only
     * this window ends the wait, so a window that opens by itself later does not take the stage when the request failed
     * or the dialog went away first (review of f1bbcef..f1c51b2, 2026-12-04).
     */
    var expectedDisplayWindow: UInt? = null

    /** The count of pictures asked for that arrived or failed, as last taken (A-34). */
    var seenPicture: UInt = 0u

    /** Where another client has the server's pointer, by the window it is over (G-118); gone once this device points itself. */
    var remotePointers by mutableStateOf<Map<UInt, uniffi.dm_android.RemotePointer>>(emptyMap())

    /** The pointer moved and [remotePointers] is about to be read: up to 60 moves a second come, one read is on its way. */
    val isPointerReadPending = java.util.concurrent.atomic.AtomicBoolean(false)
}

class ClientViewModel : ViewModel() {
    var screen by mutableStateOf<AppScreen>(AppScreen.Servers)

    /** The saved servers (A-04); set by the activity, which owns the Keystore vault. */
    var library: ServerLibrary? = null
    var savedServers by mutableStateOf<List<SavedServerEntry>>(emptyList())
        private set

    /** The saved choices (A-12), `settings.json` in the files folder; set by the activity. */
    var settingsStore: SettingsStore? = null

    /** The device's clipboard and the notifications, set by the activity (A-33). */
    var clipboard: ClipboardBridge? = null
    var notifier: RemoteNotifier? = null

    /** The app's context, for what touches files (picked documents, the picture to save); set by the activity (A-34). */
    var appContext: android.content.Context? = null

    /** Open the system's pickers (the activity registers them): files to send, and where to save a window picture. */
    var openFilePicker: (() -> Unit)? = null
    var openPictureSaver: ((String) -> Unit)? = null

    /** The window the files being picked are for (the stage may change while the picker is in front). */
    private var filePickerTarget: Pair<String, UInt>? = null

    /** A window picture was asked for and has not come yet. */
    var isTakingPicture by mutableStateOf(false)
        private set

    /**
     * The session a window picture was asked of, while it is awaited, and the number of the latest attempt (a request that
     * could not be made reports its failure only while it is still the latest). The session keeps the request ID it waits
     * for and drops other answers (`Session.request_window_picture`, A-62 stage 6); every request and cancel gives it the
     * attempt, and an answer is acted on only while its attempt is still the latest: a cancel and a new request can come
     * while an earlier answer is on its way back from the IO thread (review of 88e8c73..c31532d, R5).
     */
    private var pictureSession: Session? = null
    private var pictureAttempt = 0

    /** The picture that arrived, shown until the user is done with it. */
    var picture by mutableStateOf<WindowPictureData?>(null)

    /** Why a picture, or saving it, failed: (title, reason), shown as an alert. */
    var fileFailure by mutableStateOf<Pair<String, String>?>(null)

    /** Asks the user for the permission to show notifications (the activity owns the request). */
    var requestNotificationPermission: (() -> Unit)? = null
    private var hasAskedForNotificationPermission = false

    /** The server's clipboard that is not on the device's yet: Android takes a write only while the app has the focus. */
    private var pendingClipboard: ClipboardPayload? = null
    var hasWindowFocus = false

    /** `host:port` and notification of taps that wait for their connection to come up. */
    private val pendingNotificationOpens = mutableMapOf<String, Pair<UInt, String?>>()

    /** The app's private files folder: the order things were opened in and the app icons are kept there (A-13). */
    var dataDirectory = ""

    /** The connections, by `host:port`, in the order they were made. */
    val connections = mutableStateMapOf<String, ServerConnection>()

    /** The server whose screen is shown (`host:port`), connected or being connected. */
    var viewedServerId by mutableStateOf<String?>(null)
        private set

    /** The server whose window is on the stage (set with [stageWindowId]). */
    var stageServerId by mutableStateOf<String?>(null)
        private set

    private val stageConnection: ServerConnection? get() = stageServerId?.let { connections[it] }
    private val viewedConnection: ServerConnection? get() = viewedServerId?.let { connections[it] }

    /** The connection the screen in front is about: the stage's while a window is on the stage, else the one being viewed. */
    private val contextConnection: ServerConnection? get() = controlsServerId?.let { connections[it] } ?: stageConnection ?: viewedConnection
    private val session: Session? get() = contextConnection?.session

    /** `host:port` of the server whose screen is shown, for the header and the selection in the list. */
    val connectedServerId: String? get() = viewedServerId

    /** What the connection in front said last (see [contextConnection]). */
    val snapshot: Snapshot? get() = contextConnection?.snapshot

    var settings by mutableStateOf<DeviceSettings?>(null)
        private set

    /** Reads the saved choices; what the stage shows follows them from now on. */
    fun loadSettings() {
        val store = settingsStore ?: return
        val saved = store.settings()
        settings = saved
        // Read here too, not only with the tutorial at launch: a process made again (`savedInstanceState`) offers no tutorial.
        hasSeenHints = store.hasSeenHints()
        defaultTouchMode = if (saved.touchIsTrackpad) TouchMode.Trackpad else TouchMode.Touch
        keepsWindowSize = saved.keepsWindowSize
    }

    /** Changes and saves a choice. The two the stage reads (`touchMode`, `keepsWindowSize`) have their own setters. */
    fun updateSettings(change: (DeviceSettings) -> DeviceSettings) {
        val store = settingsStore ?: return
        val previous = settings ?: store.settings()
        val next = change(previous)
        settings = next
        settingsUpdates.trySend(next)
        // "Automatic" brings the keyboards never asked about to the screen; any other layout takes them back.
        if (next.keyboardLayout != previous.keyboardLayout) refreshKeyboards()
    }

    /** The camera is open to read a pairing QR code (A-36). */
    var isScanningQr by mutableStateOf(false)

    /**
     * "Identify Keyboard" is up for a keyboard (A-47, [KeyboardIdentificationDialog]); null while it is not. `isAutomatic`: it came
     * up by itself for a keyboard that was never asked about, so closing it without a result skips the keyboard for good;
     * opened from the settings, closing it leaves what was found.
     */
    var keyboardIdentification by mutableStateOf<KeyboardIdentificationRequest?>(null)
        private set

    /** The keyboards "Identify Keyboard" can be asked about that are attached now, with what was found (the settings list them). */
    var attachedKeyboards by mutableStateOf<List<AttachedKeyboard>>(emptyList())
        private set

    /** The keyboards waiting for the screen to come up by itself, one at a time, by descriptor. */
    private val identificationQueue = ArrayDeque<String>()

    /**
     * Keyboards never asked about that have not typed yet, by descriptor: one goes into [identificationQueue] at its first key
     * ([noteKeyboardKey], A-63). A mouse with programmable buttons (Logitech's MX Anywhere 2S) also attaches a keyboard that says
     * it has every key but never sends one, so asking when a keyboard is attached put the screen up for a mouse.
     */
    private val keyboardsAwaitingKey = mutableSetOf<String>()

    /** A `deskmelt://pair` link that came from outside: shown for the user to confirm, never acted on by itself. */
    var pendingPairingLink by mutableStateOf<PairingLinkInfo?>(null)

    /** What the add-server form starts with (a saved server whose code is missing, to type it again). */
    var addServerHost = ""
    var addServerPort = 47800

    fun refreshServers() {
        val current = library ?: return
        savedServers = current.servers()
    }

    /** Forgetting a server disconnects it, as on the iPad. */
    fun forgetServer(id: String) {
        disconnect(id)
        if (viewedServerId == id) viewedServerId = null
        library?.forget(id)
        // On the thread that writes `widgets.json` too, so that a choice on its way cannot bring the server back.
        viewModelScope.launch(widgetDispatcher) { forgetWidgetSelection(dataDirectory, id) }
        refreshServers()
    }

    /** The server is the one this app is connected to (or connecting to), not one whose connection failed or ended. */
    fun isConnectedTo(id: String): Boolean {
        val connection = connections[id] ?: return false
        val state = connection.snapshot?.state
        return state == null || (state !is ConnectionState.Failed && state !is ConnectionState.Closed)
    }

    /** The windows open here, over every connection (the list's "Windows (n)"). */
    fun openWindowCount(): Int = connections.values.sumOf { connection -> connection.snapshot?.windows?.count { it.isOpen } ?: 0 }

    /**
     * Back from the server's screen to the list: the connection and the open windows stay, as on the iPad, where the list
     * of servers is not a way to disconnect. Choosing the same server again returns to its screen; "Disconnect" ends it.
     */
    fun leaveToList() {
        screen = AppScreen.Servers
        refreshServers()
    }

    /** The screen the settings were opened over; Back from them returns there (as the iPad's settings sheet does). */
    private var settingsReturn: AppScreen = AppScreen.Servers

    /** Set by [openSettings] to open Touch › Key Palette; the settings read it once ([consumeKeyPaletteStart]). */
    private var opensKeyPalette = false

    /** Opens the settings, at Touch › Key Palette when [toKeyPalette] (the bar's "Manage Presets…"). */
    fun openSettings(toKeyPalette: Boolean = false) {
        if (screen != AppScreen.Settings) settingsReturn = screen
        opensKeyPalette = toKeyPalette
        screen = AppScreen.Settings
    }

    /**
     * On a wide screen the settings open over the stage, in a dialog, and the window stays where it is (A-29); elsewhere
     * [openSettings] takes the stage's place.
     */
    var isSettingsOverStage by mutableStateOf(false)
        private set

    fun openSettingsOverStage(toKeyPalette: Boolean = false) {
        opensKeyPalette = toKeyPalette
        isSettingsOverStage = true
    }

    fun closeSettingsOverStage() {
        isSettingsOverStage = false
        // The stage stayed composed under the dialog, so nothing else reads back a preset edited there (keys added to the
        // app's preset showed only after the bar was hidden and shown again).
        refreshPalette()
    }

    /** Whether the settings were opened for the key palette; true once. */
    fun consumeKeyPaletteStart(): Boolean = opensKeyPalette.also { opensKeyPalette = false }

    fun closeSettings() {
        screen = settingsReturn
    }

    /** The user dismissed the connection's last error. */
    fun clearError() {
        session?.clearError()
    }

    /** "Disconnect": the connection ends and the list shows. */
    fun leaveServer() {
        viewedServerId?.let { disconnect(it) }
        screen = AppScreen.Servers
        refreshServers()
    }

    /** The latest S-A5 input events (newest last), also written to logcat under `DeskMeltIme`. */
    val imeEvents = mutableStateListOf<String>()

    fun imeEvent(description: String) {
        Log.i("DeskMeltIme", description)
        imeEvents.add(description)
        while (imeEvents.size > 12) imeEvents.removeAt(0)
    }

    /** S-A6: the controllers and the latest controller events, also in logcat under `DeskMeltPad`. */
    val padDevices = mutableStateListOf<String>()
    val padEvents = mutableStateListOf<String>()
    val gamepadProbe = GamepadProbe { description ->
        Log.i("DeskMeltPad", description)
        padEvents.add(description)
        while (padEvents.size > 14) padEvents.removeAt(0)
    }

    fun refreshPadDevices() {
        val devices = gamepadProbe.devices()
        padDevices.clear()
        padDevices.addAll(devices)
        devices.forEach { Log.i("DeskMeltPad", "device $it") }
    }

    /**
     * Reads the keyboards attached now (A-47): the store is told which they are (a new connection's hello speaks for the one in
     * use, and what a keyboard that is gone showed is forgotten), the settings list them, and while the layout is "Same as the
     * Remote Machine" the ones never asked about are queued for [KeyboardIdentificationDialog], one at a time. Called when the
     * app comes to the front and whenever an input device comes, goes or changes.
     */
    fun refreshKeyboards() {
        val store = settingsStore ?: return
        val keyboards = android.view.InputDevice.getDeviceIds().toList()
            .mapNotNull { android.view.InputDevice.getDevice(it) }
            .filter(::isIdentifiableKeyboard)
        store.setConnectedKeyboards(keyboards.map { it.descriptor })
        attachedKeyboards = keyboards.map { AttachedKeyboard(it.descriptor, it.name, store.keyboardIdentification(it.descriptor)) }
        identificationQueue.removeAll { descriptor -> keyboards.none { it.descriptor == descriptor } }
        keyboardsAwaitingKey.removeAll { descriptor -> keyboards.none { it.descriptor == descriptor } }
        // The screen of a keyboard that was unplugged closes without a result: it is asked about when it comes back.
        keyboardIdentification?.let { request -> if (keyboards.none { it.descriptor == request.descriptor }) keyboardIdentification = null }
        if ((settings ?: store.settings()).keyboardLayout == KeyLayout.AUTOMATIC) {
            for (keyboard in keyboards) {
                val descriptor = keyboard.descriptor
                if (store.keyboardIdentification(descriptor) == null && descriptor !in identificationQueue &&
                    keyboardIdentification?.descriptor != descriptor
                ) {
                    keyboardsAwaitingKey.add(descriptor)
                } else {
                    keyboardsAwaitingKey.remove(descriptor)
                }
            }
        } else {
            identificationQueue.clear()
            keyboardsAwaitingKey.clear()
        }
        showNextKeyboardIdentification()
    }

    /** A key of a hardware keyboard went down: a keyboard never asked about is asked about now (modifier keys alone do not count). */
    fun noteKeyboardKey(event: android.view.KeyEvent) {
        if (event.action != android.view.KeyEvent.ACTION_DOWN || event.repeatCount != 0) return
        if (android.view.KeyEvent.isModifierKey(event.keyCode)) return
        val descriptor = event.device?.descriptor ?: return
        if (!keyboardsAwaitingKey.remove(descriptor)) return
        identificationQueue.addLast(descriptor)
        showNextKeyboardIdentification()
    }

    /** A keyboard "Identify Keyboard" can be asked about: a real external one with letters, not a controller or a virtual device. */
    private fun isIdentifiableKeyboard(device: android.view.InputDevice): Boolean =
        !device.isVirtual && device.isExternal && device.supportsSource(android.view.InputDevice.SOURCE_KEYBOARD) &&
            device.keyboardType == android.view.InputDevice.KEYBOARD_TYPE_ALPHABETIC

    private fun showNextKeyboardIdentification() {
        // The tutorial comes first (G-76): "Identify Keyboard" waits until it is closed.
        if (keyboardIdentification != null || isWelcomeShown) return
        val descriptor = identificationQueue.removeFirstOrNull() ?: return
        val keyboard = attachedKeyboards.firstOrNull { it.descriptor == descriptor } ?: return
        keyboardIdentification = KeyboardIdentificationRequest(descriptor, keyboard.name, isAutomatic = true)
    }

    /** The settings ask about one of the attached keyboards again. */
    fun identifyKeyboard(descriptor: String) {
        val keyboard = attachedKeyboards.firstOrNull { it.descriptor == descriptor } ?: return
        keyboardIdentification = KeyboardIdentificationRequest(descriptor, keyboard.name, isAutomatic = false)
    }

    /**
     * The settings forget what was found for keyboard `descriptor`, or that it was skipped (G-98): it counts as never asked
     * about, so with the layout "Automatic" its next key brings up "Identify Keyboard" again.
     */
    fun forgetKeyboardIdentification(descriptor: String) {
        settingsStore?.forgetKeyboardIdentification(descriptor)
        // The connections' next hello (a reconnect) no longer speaks for what was forgotten, as on the iPad (R20).
        connections.values.forEach { it.session?.refreshKeyboardType() }
        refreshKeyboards()
    }

    /** The screen found the keyboard's layout (`keyboardType`: 40 ANSI, 41 ISO, 42 JIS) and the user is done. */
    fun finishKeyboardIdentification(keyboardType: UInt) {
        val request = keyboardIdentification ?: return
        val result = uniffi.dm_android.keyboardIdentifiedForType(keyboardType) ?: return
        settingsStore?.setKeyboardIdentification(request.descriptor, request.name, result)
        closeKeyboardIdentification()
    }

    /** The screen was closed without a result: an automatic one skips the keyboard for good, one from the settings changes nothing. */
    fun dismissKeyboardIdentification() {
        val request = keyboardIdentification ?: return
        if (request.isAutomatic) settingsStore?.setKeyboardIdentification(request.descriptor, request.name, KeyboardIdentified.SKIPPED)
        closeKeyboardIdentification()
    }

    private fun closeKeyboardIdentification() {
        keyboardIdentification = null
        refreshKeyboards()
    }

    // MARK: Desktop widgets (A-66, the iPad's I-61, G-102)

    /** The server (`host:port`) whose chosen widgets are over the stage ([WidgetOverlay]); null while none are. */
    var widgetOverlayServerId by mutableStateOf<String?>(null)
        private set

    /** The server whose widgets are being chosen ([WidgetPicker]); null while the picker is not up. */
    var widgetPickerServerId by mutableStateOf<String?>(null)
        private set

    /** The picker came from the stage: once it is done, the chosen widgets come over the stage. */
    private var widgetPickerShowsAfter = false

    /** One thread, so that showing and hiding reach the connection in the order they were asked. */
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    private val widgetDispatcher = Dispatchers.IO.limitedParallelism(1)

    fun widgetSnapshotOf(serverId: String): Snapshot? = connections[serverId]?.snapshot

    /** The JPEG of a widget's latest picture (call off the main thread). */
    fun widgetPictureOf(serverId: String, windowId: UInt): ByteArray? = connections[serverId]?.session?.widgetPicture(windowId)

    /** Three fingers swiped up, or the "…" menu: the widgets of the stage's server come up, or go when they are up. With
     * none chosen the user chooses first (as on the iPad). */
    fun toggleWidgets() {
        if (widgetOverlayServerId != null) {
            closeWidgets()
            return
        }
        val serverId = stageServerId ?: return
        val snapshot = connections[serverId]?.snapshot ?: return
        if (!snapshot.supportsWidgets) return
        if (snapshot.widgets.chosenKeys.isEmpty()) chooseWidgets(serverId, showsAfter = true) else showWidgets(serverId)
    }

    /**
     * The tokens of the overlay's and the picker's shows (`Session.showWidgets`): hiding ends only that show. Read and
     * written on [widgetDispatcher] only.
     */
    private var overlayWidgetToken: ULong? = null
    private var pickerWidgetToken: ULong? = null

    private fun showWidgets(serverId: String) {
        widgetOverlayServerId = serverId
        // Nothing reaches the remote window behind them: what the keyboard and the controllers hold is let go now
        // (review 09b174a..aab214b, Codex R1 / R3, agy R5), and their presses and axes wait until the widgets close.
        resetPad()
        val session = connections[serverId]?.session ?: return
        viewModelScope.launch(widgetDispatcher) { overlayWidgetToken = session.showWidgets(false) }
    }

    fun closeWidgets() {
        val serverId = widgetOverlayServerId ?: return
        widgetOverlayServerId = null
        val session = connections[serverId]?.session ?: return
        viewModelScope.launch(widgetDispatcher) {
            overlayWidgetToken?.let(session::hideWidgets)
            overlayWidgetToken = null
        }
    }

    /**
     * The app went to the background with the widgets or their picker up: their pictures stop until it comes back
     * ([resumeWidgets]).
     */
    fun pauseWidgets() {
        val overlay = widgetOverlayServerId?.let { connections[it]?.session }
        val picker = widgetPickerServerId?.let { connections[it]?.session }
        if (overlay == null && picker == null) return
        viewModelScope.launch(widgetDispatcher) {
            if (overlay != null) overlayWidgetToken?.let(overlay::hideWidgets)
            if (picker != null) pickerWidgetToken?.let(picker::hideWidgets)
            overlayWidgetToken = null
            pickerWidgetToken = null
        }
    }

    fun resumeWidgets() {
        val overlay = widgetOverlayServerId?.let { connections[it]?.session }
        val picker = widgetPickerServerId?.let { connections[it]?.session }
        if (overlay == null && picker == null) return
        viewModelScope.launch(widgetDispatcher) {
            if (overlay != null) overlayWidgetToken = overlay.showWidgets(false)
            if (picker != null) pickerWidgetToken = picker.showWidgets(true)
        }
    }

    /** The picker of `serverId`'s widgets: from the stage ([showsAfter]) or from the server screen. */
    fun chooseWidgets(serverId: String, showsAfter: Boolean) {
        closeWidgets()
        widgetPickerShowsAfter = showsAfter
        widgetPickerServerId = serverId
        val session = connections[serverId]?.session ?: return
        viewModelScope.launch(widgetDispatcher) { pickerWidgetToken = session.showWidgets(true) }
    }

    fun finishChoosingWidgets() {
        val serverId = widgetPickerServerId ?: return
        widgetPickerServerId = null
        val session = connections[serverId]?.session ?: return
        val showsAfter = widgetPickerShowsAfter
        viewModelScope.launch {
            // After the choices still on their way (the same thread): what is chosen now.
            val hasChosen = withContext(widgetDispatcher) {
                pickerWidgetToken?.let(session::hideWidgets)
                pickerWidgetToken = null
                session.supportsWidgets() && session.widgets().chosenKeys.isNotEmpty()
            }
            if (showsAfter && hasChosen && stageServerId == serverId && widgetPickerServerId == null) showWidgets(serverId)
        }
    }

    /**
     * The picker's changes to the chosen widgets of `serverId` (kept in `widgets.json`). Each is applied in turn on
     * [widgetDispatcher] to the latest choice, not to the one the picker last drew, so that quick taps are all kept.
     */
    fun toggleWidgetKey(serverId: String, key: String) = changeWidgetKeys(serverId) { it.toggleWidgetKey(key) }

    fun moveWidgetKey(serverId: String, key: String, offset: Int) = changeWidgetKeys(serverId) { it.moveWidgetKey(key, offset) }

    fun forgetMissingWidgetKeys(serverId: String) = changeWidgetKeys(serverId) { it.forgetMissingWidgetKeys() }

    private fun changeWidgetKeys(serverId: String, change: (Session) -> Unit) {
        val session = connections[serverId]?.session ?: return
        viewModelScope.launch(widgetDispatcher) {
            change(session)
            refresh.trySend(Unit)
        }
    }

    // MARK: Onboarding (A-53, the iPad's I-53)

    /** The welcome tutorial is up ([WelcomeDialog]). */
    var isWelcomeShown by mutableStateOf(false)
        private set

    /** The list of the stage's gestures is up ([ShortcutSheet]). */
    var isShortcutSheetShown by mutableStateOf(false)

    /** The hint shown over the stage (its name, `dm_client_core::onboarding::Hint`); null while none is. */
    var stageHint by mutableStateOf<String?>(null)
        private set

    /** A hint was shown already: "Show Hints Again" is dimmed while none was. */
    var hasSeenHints by mutableStateOf(false)
        private set

    /** At launch: the tutorial while the setting asks for it (`isSuppressed`: a test start asked for none). */
    fun offerWelcomeAtLaunch(isSuppressed: Boolean) {
        val store = settingsStore ?: return
        hasSeenHints = store.hasSeenHints()
        if (store.showsWelcomeAtLaunch(isSuppressed)) isWelcomeShown = true
    }

    /** "Show Tutorial…" in the stage's menu or the settings. */
    fun showWelcome() {
        isWelcomeShown = true
    }

    /** The tutorial was closed; `showsAgainAtLaunch` is false when "Don't show this again" was checked. */
    fun closeWelcome(showsAgainAtLaunch: Boolean) {
        isWelcomeShown = false
        if (settings?.showsWelcomeOnLaunch != showsAgainAtLaunch) updateSettings { it.copy(showsWelcomeOnLaunch = showsAgainAtLaunch) }
        showNextKeyboardIdentification()
    }

    /** Shows the hint `event` has, once: it counts as seen as it appears. Nothing while another hint or the tutorial is up. */
    fun offerHint(event: uniffi.dm_android.OnboardingEvent) {
        if (stageHint != null || isWelcomeShown) return
        val store = settingsStore ?: return
        val name = store.hintFor(event) ?: return
        store.markHintSeen(name)
        hasSeenHints = true
        stageHint = name
    }

    fun dismissHint() {
        stageHint = null
    }

    /** The hint shown over a server's screen (G-80, `server.firstShow`); null while none is. */
    var serverHint by mutableStateOf<String?>(null)
        private set

    /** Shows the server screen's hint once, while that screen is what shows (not under the stage, a hint or the tutorial). */
    fun offerServerHint() {
        if (serverHint != null || stageHint != null || isWelcomeShown || isOnStage) return
        val store = settingsStore ?: return
        val name = store.hintFor(uniffi.dm_android.OnboardingEvent.SERVER_SHOWN) ?: return
        store.markHintSeen(name)
        hasSeenHints = true
        serverHint = name
    }

    fun dismissServerHint() {
        serverHint = null
    }

    /** Settings › General › "Show Hints Again". */
    fun resetHints() {
        settingsStore?.resetHints()
        hasSeenHints = false
    }

    /** The window the stage shows (A-03); null while the probe/list screen is. */
    var stageWindowId by mutableStateOf<UInt?>(null)
        private set

    /**
     * A physical keyboard types with the device's own input method (Gboard) in the window on the stage (A-43): what it composes
     * is sent as text, and the keys the input method has no use for (shortcuts, Return and the arrows when nothing is being
     * composed) still go to the remote window. The setting "Use This Device's Input Method" is the starting value of each
     * window; the stage's menu changes it for the window.
     */
    var usesLocalInputMethod by mutableStateOf(false)
        private set

    fun chooseLocalInputMethod(isEnabled: Boolean) {
        // A key held in the mode we leave belongs to it: its release would be judged by the new mode (an input method's key,
        // not the remote window's) and the remote key would stay down (R4 of the review of 2026-11-24).
        releaseKeys()
        usesLocalInputMethod = isEnabled
        isImeComposing = false
        typedHardwareKeys.clear()
    }

    /** The input method is composing text now (what the stage's pill shows): the editing keys are the input method's then. */
    var isImeComposing = false

    /** Hardware keys whose press was typed as text by [typeUnconsumedKey], so that their release is consumed too. */
    private val typedHardwareKeys = mutableSetOf<Int>()

    /** Puts a window of a server on the stage, or takes the stage away (null). */
    private fun setStage(windowId: UInt?, serverId: String? = viewedServerId) {
        if (stageWindowId != windowId) chooseLocalInputMethod(windowId != null && settings?.usesLocalInputMethod == true)
        stageWindowId = windowId
        stageServerId = if (windowId == null) null else serverId
        updateWatching()
        // The widgets belong to the server of the window they were asked over (G-102).
        if (widgetOverlayServerId != null && widgetOverlayServerId != stageServerId) closeWidgets()
        // The settings opened over the stage go with it ("Add Server…" in the tutorial opened from them leaves the stage).
        if (windowId == null) {
            isSettingsOverStage = false
            // So is "App Controls…": left open, it came back by itself on the next window of the same app (review 2026-12-08).
            isAppControlsOpen = false
            appControlsKey = null
        }
        syncSurface()
    }

    /** How a finger points when the stage's app has no mode of its own: the setting "Default Touch". A debug launch (`--es touch`) sets it for that run only. */
    var defaultTouchMode by mutableStateOf(TouchMode.Touch)

    /** The mode chosen for the stage's app (A-18); null when it follows [defaultTouchMode]. */
    var appTouchMode by mutableStateOf<TouchMode?>(null)
        private set

    /** How a finger points on the stage (A-09): the app's own mode, else the default. */
    val touchMode: TouchMode get() = appTouchMode ?: defaultTouchMode

    /** The setting "Default Touch": kept for the next launch. */
    fun chooseTouchMode(mode: TouchMode) {
        defaultTouchMode = mode
        updateSettings { it.copy(touchIsTrackpad = mode == TouchMode.Trackpad) }
    }

    /**
     * Chooses the touch mode of the stage's app, remembered for the app on every server; null removes the choice (the app
     * follows the default again).
     */
    fun chooseAppTouchMode(mode: TouchMode?) {
        val app = stageApp() ?: return
        settingsStore?.paletteSetTouchOverride(app.first, app.second, mode?.let { it == TouchMode.Trackpad })
        refreshPalette()
    }

    /** Keep mode (the window keeps its size; pinching zooms the video) rather than fit (the window takes the stage's size). */
    var keepsWindowSize by mutableStateOf(false)
        private set

    /** Debug launches only (`--es zoom`): the zoom the stage applies once, to check the picture without a pinch. */
    var debugZoom: Double? = null

    /**
     * The default for the windows opened from now on (the setting "Window Size", as the iPad's `windowSizeMode`): windows that
     * are open keep the mode they have. [keeps]: keep mode. [persist]: kept for the next launch (not for a debug launch's
     * `--es size`).
     */
    fun setWindowSizeMode(keeps: Boolean, persist: Boolean = true) {
        keepsWindowSize = keeps
        if (persist) updateSettings { it.copy(keepsWindowSize = keeps) }
    }

    /** Whether the window on the stage keeps its own size: its own mode, or the default until its size is known. */
    fun stageWindowKeepsSize(): Boolean {
        val windowId = stageWindowId ?: return keepsWindowSize
        val size = snapshot?.windowSizes?.firstOrNull { it.windowId == windowId } ?: return keepsWindowSize
        return !size.isFit
    }

    /** Fit or keep for the window on the stage only (its menu, as the iPad's per-window toggle); the setting is not touched. */
    fun setStageWindowKeepsSize(keeps: Boolean) {
        val windowId = stageWindowId ?: return
        val current = session ?: return
        viewModelScope.launch(Dispatchers.IO) {
            current.setKeepsWindowSize(windowId, keeps)
            // Back to fit: the window takes the stage's size again.
            if (!keeps) lastStageSizeDp?.let { (width, height) -> current.resizeWindow(windowId, width.toDouble(), height.toDouble()) }
        }
    }

    /**
     * The window got its stream back after a reconnect: in fit mode it may have another size now (the server was restarted,
     * or the window was resized while away) and the stage's has not changed, so it asks for the stage's size again.
     */
    fun refitStage() {
        // The stage asks for its size again when the app is back ([focusStage]).
        if (stageHold.isHeld) return
        val windowId = stageWindowId ?: return
        lastStageSizeDp?.let { (width, height) -> session?.resizeWindow(windowId, width.toDouble(), height.toDouble()) }
    }

    /** The software keyboard covers part of the stage: the server reports the text caret, to keep it in sight. */
    fun setCaretTracking(isEnabled: Boolean) {
        val windowId = stageWindowId ?: return
        session?.setCaretTracking(windowId, isEnabled)
    }
    private var resizeJob: kotlinx.coroutines.Job? = null
    private var lastStageSizeDp: Pair<Float, Float>? = null
    /** The last size the stage kept (`resizeStage`): the size before one that only led into Picture in Picture. */
    private var settledStageSizeDp: Pair<Float, Float>? = null

    // MARK: Picture in Picture (A-79)

    /** The device has Picture in Picture. */
    var canUsePictureInPicture by mutableStateOf(false)

    /** The app is in the system's Picture in Picture window: the stage shows its video only, and nothing asks for a size. */
    var isInPictureInPicture by mutableStateOf(false)
        private set

    /** The picture on the stage as Picture in Picture would show it; null without one. */
    var watchedPicture by mutableStateOf<WatchedPicture?>(null)

    /** Puts the app into Picture in Picture (the activity does it). */
    var enterPictureInPicture: (() -> Unit)? = null

    /** The system's file picker or its "save as" screen is in front: leaving the app for it is no wish to watch the window. */
    var isSystemPickerOpen by mutableStateOf(false)

    /** Something is over the stage, or the stage has no picture of a window: Picture in Picture does not start there. */
    val canStartPictureInPicture: Boolean
        get() = canUsePictureInPicture && stageWindowId != null && controlsServerId == null && watchedPicture != null &&
            !isSystemPickerOpen && !isSettingsOverStage && !isAppControlsOpen && !isScanningQr && picture == null && !isWelcomeShown &&
            !isShortcutSheetShown && widgetPickerServerId == null && widgetOverlayServerId == null && keyboardIdentification == null &&
            fileFailure == null && pendingPairingLink == null && stageSheetCount == 0

    fun pictureInPictureChanged(isIn: Boolean) {
        if (isIn == isInPictureInPicture) return
        isInPictureInPicture = isIn
        if (isIn) {
            // The stage may have been measured in the small window just before this was told: the remote window keeps its size.
            if (resizeJob?.isActive == true) {
                resizeJob?.cancel()
                // None when no size has settled yet: the stage is measured again after Picture in Picture.
                lastStageSizeDp = settledStageSizeDp
            }
            releaseKeys()
            // A reconnect brings no window to the front on the server; the stage's does when the user is back.
            connections.values.forEach { it.session?.resignFocus() }
            isStageFocusPending = stageWindowId != null
        }
        val sessions = connections.values.mapNotNull { it.session }
        viewModelScope.launch(watchDispatcher) { sessions.forEach { it.setInPictureInPicture(isIn) } }
        updateWatching()
        updateStageHold()
    }

    private val stageHold = StageHold()

    private fun updateStageHold() {
        if (!stageHold.update(isAppStopped, isInPictureInPicture)) return
        if (isStageFocusPending) focusStage()
        // What opened meanwhile, or the parent of a window that closed, goes on the stage now.
        refresh.trySend(Unit)
    }

    /** The app is not on screen at all (stopped): neither itself nor as Picture in Picture. */
    private var isAppStopped = false

    /** What the sessions were last told: nobody watches or hears any window ([isNothingWatched]). */
    private var wasNothingWatched = false

    /** The order in which the sessions are told who watches is the order it changed in. */
    private val watchDispatcher = Dispatchers.IO.limitedParallelism(1)

    /** A window is opened, shown, left and stopped in the order the user did it: a stop must not overtake its opening. */
    private val stageDispatcher = Dispatchers.IO.limitedParallelism(1)

    /** Tells every session when nobody watches it any more, or somebody does again: no video, and no sound either (A-79). */
    private fun updateWatching() {
        val isNow = isNothingWatched(isAppStopped, isInPictureInPicture, stageWindowId != null)
        if (isNow == wasNothingWatched) return
        wasNothingWatched = isNow
        val sessions = connections.values.mapNotNull { it.session }
        viewModelScope.launch(watchDispatcher) { sessions.forEach { it.setAppInBackground(isNow) } }
    }

    /** The sheets and dialogs over the stage that the stage's views keep to themselves ([StageSheetMark]). */
    private var stageSheetCount by mutableIntStateOf(0)

    fun noteStageSheet(isShown: Boolean) {
        stageSheetCount += if (isShown) 1 else -1
    }

    /** The stage's window came up while nobody could use it: it comes to the front on the server when the app is back. */
    private var isStageFocusPending = false

    /** The window the stage showed last, for the way back to it from the list ("Windows (n)"). */
    private var lastStageWindowId: UInt? = null
    private var lastStageServerId: String? = null

    /** A window that is open here, with the server it is on. */
    class OpenWindow(val serverId: String, val serverName: String, val window: uniffi.dm_android.WindowSummary)

    /** Every window open here, over all the connections (in the order the servers were connected). */
    fun openWindows(): List<OpenWindow> = connections.values.flatMap { connection ->
        val snapshot = connection.snapshot ?: return@flatMap emptyList()
        snapshot.windows.filter { it.isOpen }.map { OpenWindow(connection.serverId, snapshot.serverName, it) }
    }

    /** Back to the stage with a window that is still open: the one shown last, else the first one open. */
    fun returnToStage() {
        val open = openWindows()
        val target = open.firstOrNull { it.serverId == lastStageServerId && it.window.stageId == lastStageWindowId }
            ?: open.firstOrNull() ?: return
        enterStage(target.window.stageId, target.serverId)
    }

    /** The server's screen is shown: it is the one the screen is about, and the list takes you back to it. */
    fun viewServer(serverId: String) {
        if (serverId !in connections) return
        viewedServerId = serverId
        screen = AppScreen.Server
    }

    fun enterStage(windowId: UInt, serverId: String? = viewedServerId) {
        val current = serverId?.let { connections[it] }?.session ?: return
        setStage(windowId, serverId)
        current.setKeepsSizeByDefault(keepsWindowSize)
        viewModelScope.launch(stageDispatcher) { current.openWindow(windowId) }
    }

    /**
     * The stage goes away (the Servers button, Back, a controller's Select+Start): the window stays open, as on the iPad,
     * and is shown again from the list or the switcher. Its stream goes on (the picture is kept, not decoded).
     */
    fun leaveStage() {
        if (controlsServerId != null) {
            endControls(returnsToWindow = false)
            return
        }
        val windowId = stageWindowId ?: return
        // The stage's connection, taken before the stage goes (afterwards the screen in front is about another one).
        val current = stageConnection?.session
        lastStageWindowId = windowId
        lastStageServerId = stageServerId
        current?.releaseKeys(windowId)
        // Nobody works in it: a reconnect does not bring it to the front. The stage does when it shows it again.
        current?.resignFocus()
        setStage(null)
        resizeJob?.cancel()
        if (current == null) return
        viewModelScope.launch(stageDispatcher) {
            current.detachPad(windowId)
            // The server list shows: the open windows are in the background, which saves the servers' frames.
            current.setStageVisible(false)
        }
    }

    /**
     * Ends the viewing of a window ("Stop Viewing Window"): its stream ends and its window gets its own size back. When it
     * was on the stage, another open window (of this server first) takes the stage, as on the iPad, or the stage goes away
     * when there is none. [serverId] is the window's server: the one in front unless the switcher names another.
     */
    fun stopViewing(windowId: UInt, serverId: String? = stageServerId ?: viewedServerId, minimizesRemote: Boolean = false) {
        val current = serverId?.let { connections[it] }?.session ?: return
        val isOnStage = windowId == stageWindowId && serverId == stageServerId
        val next = if (isOnStage) {
            // The window's child windows on stages of their own end with it; a child goes back to its parent (A-65).
            val others = openWindows().filter { !(it.serverId == serverId && (it.window.stageId == windowId || it.window.parentWindowId == windowId)) }
            val parent = connections[serverId]?.snapshot?.windows?.onStage(windowId)?.parentWindowId
            others.firstOrNull { it.serverId == serverId && it.window.stageId == parent }
                ?: others.firstOrNull { it.serverId == serverId } ?: others.firstOrNull()
        } else {
            null
        }
        if (isOnStage) {
            current.releaseKeys(windowId)
            setStage(null)
            resizeJob?.cancel()
        }
        val stop = { if (minimizesRemote) current.minimizeRemote(windowId) else current.stopViewing(windowId) }
        // The window is let go before the next one opens, in one coroutine (agy R23): two would run in either order, and
        // a child's stop coming after its parent's open would leave the server's stage activity on the child.
        if (next != null && switchStage(next.serverId, next.window.stageId, from = null, first = stop)) return
        viewModelScope.launch(stageDispatcher) { stop() }
    }

    private var lastBarStop = 0L

    /**
     * The × of the stage's bar. The next window comes under it at once: the second of two quick taps does not end that one too
     * (the iPad's `WindowStage.stopViewing`).
     */
    fun stopViewingFromBar(windowId: UInt) {
        val now = android.os.SystemClock.elapsedRealtime()
        if (now - lastBarStop < 500) return
        lastBarStop = now
        stopViewing(windowId)
    }

    // MARK: Headless Mode (A-76, the iPad's `WindowStage.enterControlsOnly`)

    /**
     * The server this device's keyboard, trackpad and game pad work while no picture of it is shown ([ControlsOnlyScreen]); null
     * while the mode is off. The connection decides which of its windows gets the input (`Snapshot.controls`), and
     * [stageWindowId] follows it. It never comes back by itself when the app starts.
     */
    var controlsServerId by mutableStateOf<String?>(null)
        private set

    /** The stage covers the other screens: with a window, or with the controls that may still wait for one. */
    val isOnStage: Boolean get() = stageWindowId != null || controlsServerId != null

    /** The window the mode was entered from, which comes back when it ends; null when it began on the server's screen. */
    private var controlsOriginWindowId: UInt? = null

    /** The connection has said that the mode is on: from then on, its saying nothing means that the mode is over. */
    private var hasControlsStarted = false

    fun startControlsOnly(serverId: String) {
        val connection = connections[serverId] ?: return
        val current = connection.session ?: return
        if (controlsServerId != null || connection.snapshot?.state !is ConnectionState.Connected) return
        val origin = stageWindowId?.takeIf { stageServerId == serverId }
        // A child window with a stage of its own is a dialog over its parent here: the cursor goes over it.
        val worked = origin?.let { id -> connection.snapshot?.windows?.onStage(id)?.parentWindowId ?: id }
        resetPad()
        closeWidgets()
        resizeJob?.cancel()
        controlsOriginWindowId = origin
        hasControlsStarted = false
        controlsServerId = serverId
        if (origin != null && worked != origin) setStage(worked, serverId)
        viewModelScope.launch(Dispatchers.IO) {
            if (origin != null && worked != origin) current.detachPad(origin)
            val hasStarted = current.startControlsOnly(worked)
            withContext(Dispatchers.Main) {
                // Left while it was starting: nothing of it stays.
                if (controlsServerId != serverId) viewModelScope.launch(Dispatchers.IO) { current.endControlsOnly() }
                else if (!hasStarted) endControls(returnsToWindow = true)
            }
            refresh.trySend(Unit)
        }
    }

    /** Back to the window the mode was entered from, or to the server's screen. */
    fun leaveControlsOnly() = endControls(returnsToWindow = true)

    private fun endControls(returnsToWindow: Boolean) {
        val serverId = controlsServerId ?: return
        val connection = connections[serverId]
        val current = connection?.session
        resetPad()
        val worked = stageWindowId
        val origin = controlsOriginWindowId?.takeIf { id -> connection?.snapshot?.windows?.isOpenOnStage(id) == true }
        controlsServerId = null
        controlsOriginWindowId = null
        val shown = origin.takeIf { returnsToWindow }
        if (origin != null) {
            lastStageWindowId = origin
            lastStageServerId = serverId
        }
        setStage(shown, serverId)
        if (shown == null) current?.resignFocus()
        refreshPalette()
        if (current == null) return
        viewModelScope.launch(Dispatchers.IO) {
            if (worked != null && worked != shown) current.detachPad(worked)
            current.endControlsOnly()
            if (shown != null) current.showWindow(shown) else current.setStageVisible(false)
        }
    }

    /** The stage's window follows what the connection says the input goes to; the mode ends when the connection ended it. */
    private fun followControls(connection: ServerConnection, session: Session, current: Snapshot) {
        if (connection.serverId != controlsServerId) return
        val controls = current.controls
        if (controls == null) {
            val state = current.state
            if (hasControlsStarted || state is ConnectionState.Failed || state is ConnectionState.Closed) endControls(returnsToWindow = true)
            return
        }
        hasControlsStarted = true
        val windowId = controls.windowId
        if (windowId == stageWindowId) return
        stageWindowId?.let { previous ->
            session.releaseKeys(previous)
            viewModelScope.launch(Dispatchers.IO) { session.detachPad(previous) }
        }
        setStage(windowId, connection.serverId)
        if (windowId != null) session.showWindow(windowId) else session.resignFocus()
        refreshPalette()
    }

    /** What the controls work on: a window of the list, or null for what the other device shows. */
    fun chooseControlled(windowId: UInt?) {
        val current = session ?: return
        viewModelScope.launch(Dispatchers.IO) { current.chooseControlled(windowId) }
    }

    /** The window that takes the controls' input is up: it comes to the front, and keeps its size. */
    fun focusControlled() {
        val windowId = stageWindowId ?: return
        giveFocus(windowId)
        session?.requestMenuBar(windowId)
        refreshPalette()
    }

    // MARK: The server's pointer, moved by another client (G-118)

    /** Where that pointer is over the window on the stage or over a dialog of it (the frontmost it is on); null while it is not. */
    fun stagePointer(): uniffi.dm_android.RemotePointer? {
        val pointers = stageConnection?.remotePointers ?: return null
        if (pointers.isEmpty()) return null
        return stageDialogs().asReversed().firstNotNullOfOrNull { pointers[it.windowId] } ?: stageWindowId?.let { pointers[it] }
    }

    /** This device points at the window itself now: the other one's pointer is not drawn until it moves again. */
    fun forgetStagePointer() {
        val connection = stageConnection ?: return
        if (connection.remotePointers.isNotEmpty()) connection.remotePointers = emptyMap()
    }

    /** The cursor was put where the server's pointer is: the key palette's clicks act there. */
    fun notePointer(x: Double, y: Double) {
        lastPointer = uniffi.dm_android.Pair(x, y)
    }

    /** A window that is opened again starts without a pointer: the one drawn over it before its stream ended is gone. */
    private fun forgetPointersOfClosedWindows(connection: ServerConnection, session: Session) {
        if (connection.remotePointers.isEmpty()) return
        val left = session.remotePointers().mapTo(mutableSetOf()) { it.windowId }
        if (!left.containsAll(connection.remotePointers.keys)) connection.remotePointers = connection.remotePointers.filterKeys { it in left }
    }

    private fun readRemotePointers(connection: ServerConnection) {
        if (connection.isPointerReadPending.getAndSet(true)) return
        viewModelScope.launch {
            connection.isPointerReadPending.set(false)
            connection.remotePointers = connection.session?.remotePointers().orEmpty().associateBy { it.windowId }
        }
    }

    /** Where the pointer last was, 0…1 of the window's picture (the keyboard keeps it in sight; the bar's clicks act there). */
    var lastPointer by mutableStateOf<uniffi.dm_android.Pair?>(null)
        private set

    fun sendInput(input: StageInput) {
        val windowId = stageWindowId ?: return
        // Typing goes to the dialog in front, when there is one (A-35).
        val isTyping = input is StageInput.Text || input is StageInput.Key
        sendInput(if (isTyping) keyWindowId ?: windowId else windowId, stageServerId, input)
    }

    /**
     * The window (server, window) whose own close button a press is on, taken here up to its release (review R4). Closing
     * may move the stage at once, so the release is matched to this target, not to the stage (review R3, 2026-12-03).
     */
    private var closeButtonPressTarget: Pair<String?, UInt>? = null

    /**
     * Whether the press is on a window's close button: a Windows window's own in the video, or the one drawn over a Mac
     * window's sharing indicator (A-65), also a child window's on a stage of its own. Then it follows the Close Button setting, as a touch on the button
     * (or the clear area over it, `RemoteCloseButtonArea`) does and as a click does on the Mac and Windows clients. This
     * catches the trackpad's cursor and a mouse; a press routed to a dialog comes here as the dialog's.
     */
    private fun takesCloseButtonPress(windowId: UInt, serverId: String?, isOnStage: Boolean, input: StageInput): Boolean {
        // The controls press what is there: their user does not see this window here ([ControlsOnlyScreen]).
        if (controlsServerId != null) return false
        val target = serverId to windowId
        when (input) {
            is StageInput.MouseDown -> {
                // A new press never inherits an earlier one that lost its release.
                closeButtonPressTarget = null
                if (input.button != uniffi.dm_android.StageButton.LEFT || !isOnCloseButton(windowId, isOnStage, input.x, input.y)) return false
                closeButtonPressTarget = target
                closeFromButton(windowId, forced = false)
                return true
            }
            is StageInput.MouseDrag -> return input.button == uniffi.dm_android.StageButton.LEFT && closeButtonPressTarget == target
            is StageInput.MouseUp -> {
                if (input.button != uniffi.dm_android.StageButton.LEFT || closeButtonPressTarget != target) return false
                closeButtonPressTarget = null
                return true
            }
            else -> return false
        }
    }

    /** Whether ([x], [y]), fractions of the window, is on its close button (see [takesCloseButtonPress]). */
    private fun isOnCloseButton(windowId: UInt, isOnStage: Boolean, x: Double, y: Double): Boolean {
        // A dialog over the window has no button drawn over it: a Mac server's child window with one has a stage of its own.
        if (!isOnStage) return false
        val window = snapshot?.windows?.onStage(windowId) ?: return false
        val px = x * window.frameWidth
        val py = y * window.frameHeight
        window.closeBounds?.takeIf { it.size == 4 }?.let { bounds ->
            return px >= bounds[0] && py >= bounds[1] && px < bounds[0] + bounds[2] && py < bounds[1] + bounds[3]
        }
        return !window.isDisplay && uniffi.dm_android.isOnMacCloseButton(px, py, window.buttonX, window.buttonY)
    }

    /** Gesture cleanup keeps the window that began it, even after another window takes the stage. */
    fun sendInput(windowId: UInt, serverId: String?, input: StageInput) {
        val isOnStage = windowId == stageWindowId && serverId == stageServerId
        if (takesCloseButtonPress(windowId, serverId, isOnStage, input)) return
        if (isOnStage) {
            when (input) {
                is StageInput.MouseMove -> lastPointer = uniffi.dm_android.Pair(input.x, input.y)
                is StageInput.MouseDown -> lastPointer = uniffi.dm_android.Pair(input.x, input.y)
                is StageInput.MouseDrag -> lastPointer = uniffi.dm_android.Pair(input.x, input.y)
                else -> Unit
            }
        }
        val session = connections[serverId]?.session ?: return
        // The trackpad's cursor goes on to the screens beside the one "Headless Mode" works on.
        if (isOnStage && controlsServerId != null) session.sendInputOnScreens(windowId, input) else session.sendInput(windowId, input)
    }

    // MARK: Keys (A-11): a hardware keyboard's keys, and the key palette above the software keyboard.

    /** The caps of the palette's preset now, with the state of its modifiers. */
    var paletteCaps by mutableStateOf<List<uniffi.dm_android.PaletteCap>>(emptyList())
        private set
    var paletteName by mutableStateOf("")
        private set

    /** Whether [paletteName] is a built-in preset's English name (shown translated). */
    var paletteIsBuiltIn by mutableStateOf(true)
        private set

    /** The id of the preset the stage's app uses, to check it in the preset menu. */
    var palettePresetId by mutableStateOf("")
        private set

    /** Whether the stage's app has its bar floating over the window instead of riding on the keyboard (A-18c). */
    var paletteIsFloating by mutableStateOf(false)
        private set

    /** The stage app's choice to show the on-screen game pad over its windows (A-38). */
    var showsVirtualGamepad by mutableStateOf(false)
        private set

    /** Where the floating bar was left and whether it is folded (one for the device). */
    var floatingPalette by mutableStateOf(uniffi.dm_android.FloatingLayout(0.5, 0.9, false))
        private set

    /** The key the stage's app is remembered by (`paletteAppKey`) and its name; null while no window is on the stage. */
    private var paletteApp by mutableStateOf<Pair<String, String>?>(null)

    /** The app of the window on the stage: its bar is the one the app was given (A-18a), the standard one at first. */
    private fun stageApp(): Pair<String, String>? {
        val windowId = stageWindowId ?: return null
        val window = snapshot?.windows?.onStage(windowId) ?: return null
        return paletteAppKey(window.appId, window.appName, window.isDisplay) to window.appName
    }

    fun refreshPalette() {
        val current = session ?: return
        val app = stageApp()
        paletteApp = app
        // The open "App Controls…" is about one app: another app on the stage closes it (the iPad's dismissAppSettingsIfNeeded, A-56).
        if (isAppControlsOpen && appControlsKey != app?.first) isAppControlsOpen = false
        if (app == null) {
            paletteName = ""
            paletteCaps = emptyList()
            appTouchMode = null
            showsVirtualGamepad = false
            return
        }
        paletteName = current.paletteName(app.first)
        paletteIsBuiltIn = current.paletteIsBuiltIn(app.first)
        settingsStore?.let { store ->
            palettePresetId = store.palettePresetId(app.first)
            paletteIsFloating = store.paletteIsFloating(app.first)
            showsVirtualGamepad = store.paletteShowsVirtualGamepad(app.first)
            floatingPalette = store.paletteFloatingLayout()
            appTouchMode = store.paletteTouchOverride(app.first)?.let { if (it) TouchMode.Trackpad else TouchMode.Touch }
        }
        paletteCaps = current.paletteCaps(app.first)
        screenKeys = current.screenKeyboardState()
    }

    /** The presets the menu of the bar's first cap lists: the built-in ones, then the user's. */
    fun palettePresets(): List<uniffi.dm_android.PalettePresetInfo> = settingsStore?.palettePresets().orEmpty()

    /** Gives the stage's app a preset (every server's window of the app follows). */
    fun choosePalette(presetId: String) {
        val app = stageApp() ?: return
        settingsStore?.paletteChoose(app.first, app.second, presetId)
        refreshPalette()
    }

    /**
     * Floats the stage's app's bar over the window, or puts it back on the keyboard. A bar no longer shown lets go of the
     * modifiers it held (nothing would show that ⌃ is down), unless the keyboard still shows it.
     */
    fun setPaletteFloating(isFloating: Boolean, isKeyboardShown: Boolean) {
        val app = stageApp() ?: return
        settingsStore?.paletteSetFloating(app.first, app.second, isFloating)
        refreshPalette()
        if (!isFloating && !isKeyboardShown) releaseKeys()
    }

    fun setFloatingCollapsed(isCollapsed: Boolean) {
        settingsStore?.paletteSetFloatingCollapsed(isCollapsed)
        refreshPalette()
    }

    // MARK: The stage's app and its game controller (A-18d)

    /** The game controller profiles the stage's options list: the built-in ones, then the user's. */
    fun gamepadProfiles(): List<uniffi.dm_android.GamepadProfileInfo> = settingsStore?.paletteGamepadProfiles().orEmpty()

    /** The id of the profile the stage's app uses (the default one unless another was chosen). */
    fun gamepadProfileId(): String = stageApp()?.let { settingsStore?.paletteGamepadProfileId(it.first) }.orEmpty()

    /** Gives the stage's app a game controller profile (remembered for the app on every server). */
    fun chooseGamepadProfile(profileId: String) {
        val app = stageApp() ?: return
        settingsStore?.paletteChooseGamepadProfile(app.first, app.second, profileId)
    }

    /** Whether the server of the stage's window has a virtual game controller to send the pad to. */
    fun hasVirtualGamepad(): Boolean = snapshot?.hasVirtualGamepad == true

    /** Whether the stage's app gets the pad as the server's virtual controller (keys until the user chooses it, as on the iPad). */
    fun sendsControllerDirectly(): Boolean = stageApp()?.let { settingsStore?.paletteSendsController(it.first) } ?: false

    fun setSendsControllerDirectly(isOn: Boolean) {
        val app = stageApp() ?: return
        settingsStore?.paletteSetSendsController(app.first, app.second, isOn)
    }

    /** Shows or hides the on-screen game pad for the stage app; remembered for the app on every server (A-38). */
    fun chooseShowsVirtualGamepad(isOn: Boolean) {
        val app = stageApp() ?: return
        settingsStore?.paletteSetShowsVirtualGamepad(app.first, app.second, isOn)
        refreshPalette()
    }

    /** The name of the app of the window on the stage (empty when there is none). */
    fun stageAppName(): String = stageApp()?.second.orEmpty()

    // MARK: Any app's controls (G-95: "App Controls…" and Settings › App Settings show the same form)

    /** The key and name of the stage's app, for [AppControlsContent]; null while no window is on the stage. */
    fun stageAppTarget(): AppTarget? = stageApp()?.let { AppTarget(it.first, it.second) }

    /** Whether [app] is the stage's: its choices act at once (the iPad's `AppControlsLive`). */
    fun isStageApp(app: AppTarget): Boolean = stageApp()?.first == app.key

    fun appPresetId(app: AppTarget): String = settingsStore?.palettePresetId(app.key).orEmpty()

    fun appIsFloating(app: AppTarget): Boolean = settingsStore?.paletteIsFloating(app.key) ?: false

    fun appTouchMode(app: AppTarget): TouchMode? =
        settingsStore?.paletteTouchOverride(app.key)?.let { if (it) TouchMode.Trackpad else TouchMode.Touch }

    fun appGamepadProfileId(app: AppTarget): String = settingsStore?.paletteGamepadProfileId(app.key).orEmpty()

    fun appShowsVirtualGamepad(app: AppTarget): Boolean = settingsStore?.paletteShowsVirtualGamepad(app.key) ?: false

    fun appSendsController(app: AppTarget): Boolean = settingsStore?.paletteSendsController(app.key) ?: false

    fun setAppPreset(app: AppTarget, presetId: String) {
        settingsStore?.paletteChoose(app.key, app.name, presetId)
        if (isStageApp(app)) refreshPalette()
    }

    /** A bar no longer shown lets go of the modifiers it held, when it is the stage's (as [setPaletteFloating]). */
    fun setAppFloating(app: AppTarget, isFloating: Boolean) {
        settingsStore?.paletteSetFloating(app.key, app.name, isFloating)
        if (isStageApp(app)) {
            refreshPalette()
            if (!isFloating) releaseKeys()
        }
    }

    fun setAppTouchMode(app: AppTarget, mode: TouchMode?) {
        settingsStore?.paletteSetTouchOverride(app.key, app.name, mode?.let { it == TouchMode.Trackpad })
        if (isStageApp(app)) refreshPalette()
    }

    fun setAppGamepadProfile(app: AppTarget, profileId: String) {
        settingsStore?.paletteChooseGamepadProfile(app.key, app.name, profileId)
    }

    fun setAppShowsVirtualGamepad(app: AppTarget, isShown: Boolean) {
        settingsStore?.paletteSetShowsVirtualGamepad(app.key, app.name, isShown)
        if (isStageApp(app)) refreshPalette()
    }

    fun setAppSendsController(app: AppTarget, isOn: Boolean) {
        settingsStore?.paletteSetSendsController(app.key, app.name, isOn)
    }

    /** The "App Controls…" sheet is open: the choices of the stage's app in one place (A-38). Opened with [openAppControls]. */
    var isAppControlsOpen by mutableStateOf(false)

    /** The app the open "App Controls…" is about (the iPad's `sheet = .app(key, name)`). */
    private var appControlsKey: String? = null

    /**
     * "App Controls…" can open: a window is on the stage and the bar shown is its app's, so that what the sheet chooses is
     * written for the app its title names (the iPad's `StageMenuModel`: `snapshot.appKey == stage.keyPalette.appKey`, A-56).
     * Right after the stage switches windows the bar is still the previous app's until [refreshPalette].
     */
    fun canOpenAppControls(): Boolean {
        val key = stageApp()?.first ?: return false
        return key == paletteApp?.first
    }

    /** Opens "App Controls…" when [canOpenAppControls]; otherwise nothing happens (the iPad's `perform(.appSettings)`). */
    fun openAppControls() {
        if (!canOpenAppControls()) return
        appControlsKey = paletteApp?.first
        isAppControlsOpen = true
    }

    /** Where the floating bar was dropped (fractions of the stage). */
    fun setFloatingPosition(x: Double, y: Double) {
        settingsStore?.paletteSetFloatingPosition(x, y)
        refreshPalette()
    }

    fun pressPalette(key: Int) {
        val windowId = keyWindowId ?: return
        val app = paletteApp ?: stageApp() ?: return
        session?.palettePress(windowId, app.first, key.toUInt(), android.os.SystemClock.uptimeMillis(), lastPointer)
        refreshPalette()
    }

    /** A character from the software keyboard: true when the bar's modifier made it a shortcut (⌃ then "c"). */
    fun paletteTyped(text: String): Boolean {
        val windowId = keyWindowId ?: return false
        val isShortcut = session?.paletteTyped(windowId, text) == true
        if (isShortcut) refreshPalette()
        return isShortcut
    }

    /**
     * A key the software keyboard sent as an event (Return, Backspace, Tab, the arrows…): sent to the remote window with the
     * bar's modifiers on it, as a hardware key has them (A-25).
     */
    fun softKey(androidKeyCode: Int, isDown: Boolean, isRepeat: Boolean) {
        val windowId = keyWindowId ?: return
        if (session?.softKey(windowId, androidKeyCode, isDown, isRepeat) == true) refreshPalette()
    }

    // MARK: The stage in two halves and the keyboard drawn in the lower one (A-75, the iPad's `StageDeck` / `ScreenKeyboard`)

    /**
     * The user asked for the two halves (Handheld Mode: the button of the keyboard with the trackpad, or the menu's row). They stay when another window comes and go
     * when the app starts again; a stage that got too small for them shows them again when it has the room.
     */
    var isSplitRequested by mutableStateOf(false)

    /** The stage has room for two halves; told by the stage. */
    var canSplitStage by mutableStateOf(false)

    /** The modifiers tapped on that keyboard (the key palette's) and its Caps Lock, as they are drawn. */
    var screenKeys by mutableStateOf<uniffi.dm_android.ScreenKeyboardState?>(null)
        private set

    fun screenKeyboardKind(isJapanese: Boolean): uniffi.dm_android.ScreenKeyboardKind =
        settingsStore?.screenKeyboardKind(isJapanese) ?: uniffi.dm_android.ScreenKeyboardKind.ANSI

    /** Nothing reaches the remote window behind the server's widgets (A-67). */
    fun takesScreenKeys(): Boolean = widgetOverlayServerId == null && keyWindowId != null

    /** A key of that keyboard went down; whether it repeats while it is held. */
    fun screenKeyDown(layout: uniffi.dm_android.ScreenKeyboardLayout, usage: Int, isFunctionOn: Boolean): Boolean {
        val windowId = keyWindowId ?: return false
        val current = session ?: return false
        current.screenKeyDown(windowId, layout, usage, isFunctionOn)
        refreshPalette()
        return current.isScreenKeyRepeating()
    }

    /** A key went up ([isCancelled]: the system took the touch); whether another one still repeats. */
    fun screenKeyUp(layout: uniffi.dm_android.ScreenKeyboardLayout, usage: Int, wasFunctionOn: Boolean, isCancelled: Boolean): Boolean {
        val windowId = keyWindowId ?: return false
        val current = session ?: return false
        current.screenKeyUp(windowId, layout, usage, wasFunctionOn, isCancelled, android.os.SystemClock.uptimeMillis())
        refreshPalette()
        return current.isScreenKeyRepeating()
    }

    fun screenKeysHold() {
        if (takesScreenKeys()) keyWindowId?.let { session?.screenKeysHold(it) }
    }

    fun screenKeyRepeat(): Boolean = takesScreenKeys() && keyWindowId?.let { session?.screenKeyRepeat(it) } == true

    /** Lets go of what is held there; the key palette keeps its modifiers. */
    fun releaseScreenKeys() {
        val windowId = keyWindowId ?: return
        session?.releaseScreenKeys(windowId)
        refreshPalette()
    }

    /** The modifiers of that keyboard for the trackpad under it (`KeyEvent.META_*`). */
    fun screenPointerMetaState(): Int = session?.screenPointerMetaState() ?: 0

    // MARK: Dialogs over the window on the stage (A-35)

    /** The dialogs of the window on the stage, in the order they opened (the last is in front). */
    fun stageDialogs(): List<uniffi.dm_android.DialogInfo> {
        val windowId = stageWindowId ?: return emptyList()
        return snapshot?.dialogs?.filter { it.parentWindowId == windowId }.orEmpty()
    }

    /** The pointer picture the server sent for the window (A-37). */
    fun cursorSprite(windowId: UInt): uniffi.dm_android.CursorSprite? = stageConnection?.session?.cursorSprite(windowId)

    /** The user is done with a menu: a Windows server, which opens menus on demand, is told to collapse it (A-37). */
    fun closeMenu() {
        val windowId = stageWindowId ?: return
        val current = session ?: return
        viewModelScope.launch(Dispatchers.IO) { current.closeMenu(windowId) }
    }

    /** The window the keyboard types into: the dialog in front, else the window on the stage. */
    private val keyWindowId: UInt? get() = stageWindowId?.let { stage -> stageDialogs().lastOrNull()?.windowId ?: stage }

    /** Attaching and detaching a dialog's surface run in the order they were asked (a detach waits for the decoder). */
    private val dialogSurfaceDispatcher = Dispatchers.IO.limitedParallelism(1)

    /**
     * The session each dialog's surface was given to, so that the detach reaches it even when the stage has moved on. A
     * window ID is the server's: two servers can have a dialog with the same one, so the server is part of the key.
     */
    private val dialogSessions = mutableMapOf<Pair<String, UInt>, Session>()

    /** A dialog's surface exists: its decoder draws on it from the next key frame. [serverId]: the dialog's server. */
    fun attachDialogSurface(serverId: String, windowId: UInt, surface: android.view.Surface) {
        val current = connections[serverId]?.session ?: return
        dialogSessions[serverId to windowId] = current
        viewModelScope.launch(dialogSurfaceDispatcher) {
            current.attachDialogWindow(windowId, NativeBridge.windowFromSurface(surface).toULong())
        }
    }

    /** A dialog's surface is gone (or the dialog closed). */
    fun detachDialogSurface(serverId: String, windowId: UInt) {
        val current = dialogSessions.remove(serverId to windowId) ?: return
        viewModelScope.launch(dialogSurfaceDispatcher) { current.detachDialogWindow(windowId) }
    }

    /** Debuggable builds log the timing of hardware keys (not which keys); set by the activity. */
    var logsKeyTimings = false

    /** The keys of a stage shortcut that went down: their release is not sent either. */
    private val swallowedKeys = mutableSetOf<Int>()

    /** A-48: a hardware keyboard's Esc, which HyperOS also turns into a Back that would leave the stage. */
    val escapeBackGuard = EscapeBackGuard()

    private fun performStageShortcut(shortcut: uniffi.dm_android.StageShortcut, windowId: UInt) {
        if (controlsServerId != null) {
            if (shortcut == uniffi.dm_android.StageShortcut.STOP_VIEWING) leaveControlsOnly()
            return
        }
        when (shortcut) {
            uniffi.dm_android.StageShortcut.STOP_VIEWING -> stopViewing(windowId)
            uniffi.dm_android.StageShortcut.PREVIOUS_WINDOW, uniffi.dm_android.StageShortcut.NEXT_WINDOW -> {
                val open = openWindows()
                val index = open.indexOfFirst { it.serverId == stageServerId && it.window.stageId == windowId }
                if (index < 0 || open.size < 2) return
                val step = if (shortcut == uniffi.dm_android.StageShortcut.NEXT_WINDOW) 1 else open.size - 1
                val target = open[(index + step) % open.size]
                switchStage(target.serverId, target.window.stageId)
            }
        }
    }

    /**
     * A key of a hardware keyboard: true when it was sent to the remote window. On the stage the key comes here from the
     * stage's view before the input method and is consumed, so the activity never sees it: "Identify Keyboard" is asked for
     * here too (A-63; review of 88e8c73..c31532d, R4 / R3). [noteKeyboardKey] acts once per keyboard, so the activity's own
     * call for the same press changes nothing.
     */
    fun hardwareKey(event: android.view.KeyEvent, isAfterIme: Boolean = false): Boolean {
        noteKeyboardKey(event)
        return dispatchHardwareKey(event, isAfterIme)
    }

    /**
     * G-89: a debuggable build lets a test record the hardware keys for the replay tests, only while the test's trigger file in
     * the app's folder asks for it (the Rust side reads it: `key_recorder`); set by the activity.
     */
    var recordsKeys = false

    /** Keys pressed while the widgets were up: their releases are not sent either. */
    private val keysKeptFromWidgets = mutableSetOf<Int>()

    private fun dispatchHardwareKey(event: android.view.KeyEvent, isAfterIme: Boolean): Boolean {
        val recorder = session?.takeIf {
            recordsKeys && it.recordKeyBegin(
                isAfterIme, event.keyCode, event.scanCode, event.metaState, event.action == android.view.KeyEvent.ACTION_DOWN,
                event.repeatCount, event.flags, event.source, event.device?.descriptor.orEmpty(), event.getUnicodeChar(0),
                event.eventTime,
            )
        }
        val handled = routeHardwareKey(event, isAfterIme)
        recorder?.recordKeyEnd(handled)
        return handled
    }

    private fun routeHardwareKey(event: android.view.KeyEvent, isAfterIme: Boolean): Boolean {
        // A-48: both ways a hardware key arrives (the stage's view before the input method, the activity after it) come through here, and
        // the first one consumes the key, so this is where an Esc that HyperOS turned into Back is seen.
        if (escapeBackGuard.isEscapeAsBack(event.keyCode, event.scanCode, isFromHardwareKeyboard = true)) {
            val isDown = event.action == android.view.KeyEvent.ACTION_DOWN
            escapeBackGuard.note(isDown, android.os.SystemClock.uptimeMillis())
            Log.i(TAG, "A-48: a hardware Esc arrived as Back (${if (isDown) "down" else "up"})")
        }
        // The server's widgets are over the stage (A-67): no key reaches the remote window behind them. Esc closes them, Back
        // (also an Esc HyperOS turned into Back) is left to their BackHandler, and the release of a key pressed before they
        // came still goes, so that no key stays down on the remote machine.
        if (event.action == android.view.KeyEvent.ACTION_UP && keysKeptFromWidgets.remove(event.keyCode)) return true
        if (widgetOverlayServerId != null && event.action == android.view.KeyEvent.ACTION_DOWN) {
            if (event.keyCode == android.view.KeyEvent.KEYCODE_BACK) return false
            if (event.keyCode == android.view.KeyEvent.KEYCODE_ESCAPE && event.repeatCount == 0) closeWidgets()
            // Only a press that began here (review 09b174a..aab214b, Codex R1 / agy R5): the repeat of a key held from
            // before goes nowhere, and its release, which the remote side no longer waits for (`showWidgets` let it go),
            // is not kept.
            if (event.repeatCount == 0) keysKeptFromWidgets.add(event.keyCode)
            return true
        }
        if (event.action == android.view.KeyEvent.ACTION_DOWN && keysKeptFromWidgets.contains(event.keyCode)) {
            // The rest of a press kept from the widgets: its repeats go nowhere either, as its release.
            if (event.repeatCount > 0) return true
            // A new press: the release of the kept one never came (the focus went), and must not take this one's.
            keysKeptFromWidgets.remove(event.keyCode)
        }
        val windowId = stageWindowId ?: return false
        if (event.action != android.view.KeyEvent.ACTION_DOWN && event.action != android.view.KeyEvent.ACTION_UP) return false
        // With the device's own input method the keys it has a use for are not sent as keys (A-43): before the input method
        // sees them it is left to take them (false); once it did not (an unconsumed key, `isAfterIme`), a character is typed.
        if (usesLocalInputMethod) {
            val isRemote = session?.localImeKeyIsRemote(
                event.scanCode, event.keyCode, event.metaState,
                event.action == android.view.KeyEvent.ACTION_DOWN, event.repeatCount > 0, isImeComposing,
                event.device?.descriptor.orEmpty(), event.getUnicodeChar(0),
            ) ?: true
            if (!isRemote) return isAfterIme && typeUnconsumedKey(event)
        }
        // Debuggable builds only, to compare the keys' timing with the frames that follow: never which key it is (what
        // is typed, a password too, must not reach logcat), only that one went down or up.
        if (logsKeyTimings) Log.v(TAG, "hardware key ${if (event.action == android.view.KeyEvent.ACTION_DOWN) "down" else "up"} repeat=${event.repeatCount}")
        // DeskMelt's own ⌃⌥⌘ shortcuts (previous and next window, stop viewing): acted on at the first press, and neither the
        // press, its repeats nor its release reach the remote window.
        val isDown = event.action == android.view.KeyEvent.ACTION_DOWN
        if (!isDown && swallowedKeys.remove(event.keyCode)) return true
        val shortcut = session?.stageShortcut(event.scanCode, event.keyCode, event.metaState, isDown, event.repeatCount > 0)
        if (shortcut != null) {
            if (isDown) {
                swallowedKeys.add(event.keyCode)
                if (event.repeatCount == 0) performStageShortcut(shortcut, windowId)
            }
            return true
        }
        val isSent = session?.hardwareKey(
            keyWindowId ?: windowId, event.scanCode, event.keyCode, event.metaState,
            event.action == android.view.KeyEvent.ACTION_DOWN, event.repeatCount > 0, usesLocalInputMethod,
            event.device?.descriptor.orEmpty(), event.getUnicodeChar(0),
        ) == true
        // Verbose (not shown unless asked for): where a hardware key went, for an automated check of dialog typing.
        if (logsKeyTimings) Log.v(TAG, "hardware key ${if (isDown) "down" else "up"} -> window #${keyWindowId ?: windowId} (stage #$windowId) sent=$isSent")
        if (isSent) refreshPalette()
        return isSent
    }

    /**
     * With the device's own input method, a key it did not take: a character key goes to the remote window as the text it
     * types (its release is consumed too), so that the remote machine's own input method does not convert it again. False
     * for a key that types nothing.
     */
    fun typeUnconsumedKey(event: android.view.KeyEvent): Boolean {
        if (event.action == android.view.KeyEvent.ACTION_UP) return typedHardwareKeys.remove(event.keyCode)
        val text = printableText(event) ?: return false
        typedHardwareKeys.add(event.keyCode)
        sendInput(StageInput.Text(text))
        return true
    }

    /**
     * Debug launches only (`--es keyburst <count>[,<interval ms>]`): once the stage is up, Shift and then the Down key held
     * down like a hardware keyboard does (Android sends the auto-repeats), through the same path as a real keyboard.
     */
    var debugKeyBurst: Pair<Int, Long>? = null

    fun runDebugKeyBurst() {
        val burst = debugKeyBurst ?: return
        val windowId = stageWindowId ?: return
        val current = session ?: return
        debugKeyBurst = null
        viewModelScope.launch(Dispatchers.Default) {
            kotlinx.coroutines.delay(2500)
            val shift = 0x1
            Log.i(TAG, "keyburst begins: ${burst.first} downs every ${burst.second} ms")
            current.hardwareKey(windowId, 42, 59, shift, true, false, false, "", 0)
            for (index in 0 until burst.first) {
                current.hardwareKey(windowId, 108, 20, shift, true, index > 0, false, "", 0)
                kotlinx.coroutines.delay(burst.second)
            }
            current.hardwareKey(windowId, 108, 20, shift, false, false, false, "", 0)
            current.hardwareKey(windowId, 42, 59, 0, false, false, false, "", 0)
            Log.i(TAG, "keyburst ends")
        }
    }

    /** Lets go of the keys held and of the bar's locked modifiers (the stage goes, or the app lost the focus). */
    fun releaseKeys() {
        val windowId = stageWindowId ?: return
        session?.releaseKeys(windowId)
        refreshPalette()
    }

    /** The window's stream is up: it comes to the front and gets the stage's size (asked for before, it was not known yet). */
    fun focusStage() {
        // Watching changes nothing on the server.
        isStageFocusPending = stageHold.isHeld
        if (stageHold.isHeld) return
        val windowId = stageWindowId ?: return
        giveFocus(windowId)
        lastStageSizeDp?.let { (width, height) -> session?.resizeWindow(windowId, width.toDouble(), height.toDouble()) }
    }

    /** The stage's window comes to the front on its server. The other servers' windows do not by themselves when they reconnect. */
    private fun giveFocus(windowId: UInt) {
        val current = session
        connections.values.forEach { connection -> connection.session?.takeIf { it !== current }?.resignFocus() }
        current?.focusWindow(windowId)
    }

    /**
     * The stage's size in dp (points); a burst of changes (a rotation, the keyboard) sends the last one after 150 ms, as on
     * the iPad (`size_ledger::SETTLE_DELAY`). A stage smaller than 200 x 200 dp asks for nothing (the Rust ledger).
     */
    fun resizeStage(widthDp: Float, heightDp: Float) {
        // The small window's size is not one for the remote window.
        if (isInPictureInPicture) return
        lastStageSizeDp = widthDp to heightDp
        val windowId = stageWindowId ?: return
        resizeJob?.cancel()
        resizeJob = viewModelScope.launch {
            kotlinx.coroutines.delay(150)
            settledStageSizeDp = widthDp to heightDp
            // The small window was closed and the stage is measured at its full size, but nobody is back: [focusStage] sends it then.
            if (stageHold.isHeld) return@launch
            session?.resizeWindow(windowId, widthDp.toDouble(), heightDp.toDouble())
        }
    }

    private val refresh = Channel<Unit>(Channel.CONFLATED)
    private val settingsUpdates = Channel<DeviceSettings>(Channel.CONFLATED)

    /** A test launch (`--es open <part of an app name>`) opens the first window whose app name contains this, once. */
    private var openWhenListed: String? = null
    private var lastStable = ""
    private var lastLine = ""
    private var lastLoggedAt = 0L

    init {
        viewModelScope.launch {
            for (next in settingsUpdates) {
                val store = settingsStore ?: continue
                withContext(Dispatchers.IO) { store.update(next) }
                for (connection in connections.values.toList()) {
                    connection.session?.applySettings(next.copy(sound = connection.soundOverride ?: next.sound))
                }
            }
        }
        viewModelScope.launch {
            while (isActive) {
                for (connection in connections.values.toList()) {
                    val session = connection.session ?: continue
                    val current = withContext(Dispatchers.IO) { session.snapshot() }
                    if (connections[connection.serverId] !== connection) continue
                    connection.snapshot = current
                    forgetPointersOfClosedWindows(connection, session)
                    if (connection.serverId == viewedServerId) openMatchingWindow(session, current)
                    // The inbox first: a window the server says the user's operation brought up (or a notification's)
                    // may have started its stream in the same snapshot, and is then expected before its arrival is seen.
                    deliverRemoteInbox(connection, session, current)
                    showAutoOpenedWindow(connection, session, current)
                    showStagedChild(connection, session, current)
                    leaveClosedWindow(connection, session, current)
                    followControls(connection, session, current)
                    if (connection === contextConnection) {
                        logAppsOnce(current)
                        log(current)
                    }
                }
                withTimeoutOrNull(500) { refresh.receive() }
            }
        }
    }

    /**
     * A window the connection opened by itself (the app launched from the list came up with one) goes on the stage, as on
     * the iPad. Its stream is already starting, so only the stage is entered. Not while another window is on the stage.
     */
    private fun showAutoOpenedWindow(connection: ServerConnection, session: Session, current: Snapshot) {
        val seq = current.autoOpenSeq
        val previous = connection.seenAutoOpen
        connection.seenAutoOpen = seq
        val state = current.state
        if (state is ConnectionState.Failed || state is ConnectionState.Closed) connection.expectedNotificationWindow = null
        // The controls stay on what they work on; a window that opens waits among the open windows.
        if (controlsServerId != null) {
            connection.expectedNotificationWindow = null
            connection.expectedDisplayWindow = null
            return
        }
        // Picture in Picture stays with its window: what opens meanwhile goes on the stage when the app is back.
        if (stageHold.isHeld) {
            val opened = current.autoOpenedWindow?.takeIf { previous != null && previous != seq } ?: return
            if (opened == connection.expectedDisplayWindow) {
                connection.expectedDisplayWindow = null
                connection.expectedNotificationWindow = opened
            }
            return
        }
        // The window expected by a notification or the server (see [ServerConnection.expectedNotificationWindow]) once its
        // stream is up, also when another window's arrival took its place in the snapshot (only the latest is in it).
        connection.expectedNotificationWindow?.let { expected ->
            val hasArrived = (previous != null && previous != seq && current.autoOpenedWindow == expected) ||
                current.windows.isOpenOnStage(expected)
            if (hasArrived) showNotificationWindow(connection, session, expected)
        }
        // The first look (a new session) only records the count.
        if (previous == null || previous == seq) return
        val windowId = current.autoOpenedWindow ?: return
        if (windowId == connection.expectedDisplayWindow) {
            connection.expectedDisplayWindow = null
            putOnStage(connection, session, windowId)
            return
        }
        if (stageWindowId != null) return
        setStage(windowId, connection.serverId)
        session.showWindow(windowId)
    }

    /**
     * A Mac server's child window with a close button (a settings window) opened on a stage of its own (P-child-stage): it
     * takes the stage when its parent, or another child of that parent, is there, as on the iPad (`WindowStage.add`);
     * otherwise it waits among the open windows.
     */
    private fun showStagedChild(connection: ServerConnection, session: Session, current: Snapshot) {
        val seq = current.stagedOpenSeq
        val previous = connection.seenStagedOpen
        connection.seenStagedOpen = seq
        if (previous == null || previous == seq) return
        val windowId = current.stagedOpenedWindow ?: return
        val parent = current.windows.onStage(windowId)?.parentWindowId ?: return
        if (connection.serverId != stageServerId || controlsServerId != null) return
        val shown = stageWindowId ?: return
        val shownParent = current.windows.onStage(shown)?.parentWindowId
        if (shown != parent && shownParent != parent) return
        if (stageHold.isHeld) connection.expectedNotificationWindow = windowId else putOnStage(connection, session, windowId)
    }

    /**
     * What the server pushed since the last look (A-33): its clipboard goes to the device's, its notifications are shown, and
     * the window a tapped notification asked for, or one the user's operation brought up on the server (G-100), is put on
     * the stage. A new session starts counting at 0.
     */
    private suspend fun deliverRemoteInbox(connection: ServerConnection, session: Session, current: Snapshot) {
        if (current.clipboardSeq != connection.seenClipboard) {
            connection.seenClipboard = current.clipboardSeq
            withContext(Dispatchers.IO) { session.takeClipboard() }?.let {
                pendingClipboard = it
                writePendingClipboard()
            }
        }
        if (current.notificationSeq != connection.seenNotifications) {
            connection.seenNotifications = current.notificationSeq
            val items = withContext(Dispatchers.IO) { session.takeNotifications() }
            val notifier = notifier
            if (notifier != null && items.isNotEmpty()) {
                if (!notifier.canPost() && !hasAskedForNotificationPermission) {
                    hasAskedForNotificationPermission = true
                    requestNotificationPermission?.invoke()
                }
                items.forEach { notifier.post(connection.serverId, it) }
            }
        }
        if (current.pictureSeq != connection.seenPicture) {
            connection.seenPicture = current.pictureSeq
            // Only the answer of the request waited for comes out of the session (others are dropped there); and only from the
            // session it was asked of (a cancel that raced the request leaves it nothing to show).
            val answer = withContext(Dispatchers.IO) { session.takePicture() }
            if (answer != null && session === pictureSession && answer.attempt == pictureAttempt.toUInt()) finishPicture(answer)
        }
        if (current.notificationOpenedSeq != connection.seenNotificationOpened) {
            connection.seenNotificationOpened = current.notificationOpenedSeq
            val windowId = current.notificationOpenedWindow
            if (windowId == null) {
                connection.expectedNotificationWindow = null
            } else if (current.windows.isOpenOnStage(windowId) && !stageHold.isHeld) {
                // Already open: no new window arrives as an auto-open.
                showNotificationWindow(connection, session, windowId)
            } else {
                // The window is being opened, and its arrival is shown by [showAutoOpenedWindow], over the window on the
                // stage. A window the user's operation brought up on the server (G-100, A-64) comes this way too; a later
                // one takes the place of an earlier one still waiting.
                connection.expectedNotificationWindow = windowId
            }
        }
    }

    /** The window a tapped notification asked for goes on the stage (it is open); another window there is left open. */
    private fun showNotificationWindow(connection: ServerConnection, session: Session, windowId: UInt) {
        connection.expectedNotificationWindow = null
        putOnStage(connection, session, windowId)
    }

    /** An open window the user asked for goes on the stage; another window there is left open. */
    private fun putOnStage(connection: ServerConnection, session: Session, windowId: UInt) {
        if (controlsServerId != null) return
        if (stageWindowId == null) {
            setStage(windowId, connection.serverId)
            session.showWindow(windowId)
        } else {
            switchStage(connection.serverId, windowId)
        }
    }

    /** Writes the server's clipboard to the device's when the app has the focus (else it waits for it, see [hasWindowFocus]). */
    fun writePendingClipboard() {
        val payload = pendingClipboard ?: return
        if (!hasWindowFocus) return
        if (clipboard?.write(payload) == true) pendingClipboard = null
    }

    /**
     * The user tapped a notification of [serverId]. False when that server is not connected: the tap waits, and the caller
     * connects (it holds the saved server and its code); the tap is sent once the connection is up.
     */
    fun openNotification(serverId: String, id: UInt, appId: String?): Boolean {
        val connection = connections[serverId]
        val session = connection?.session
        if (connection == null || session == null) {
            pendingNotificationOpens[serverId] = id to appId
            return connection != null
        }
        if (!isConnectedTo(serverId)) {
            // The connection failed or ended and its session is still here: the tap waits, and the caller connects again.
            pendingNotificationOpens[serverId] = id to appId
            return false
        }
        // The server answers with the window (`notificationOpenedSeq`), before the window's stream starts.
        viewModelScope.launch(Dispatchers.IO) { session.openNotification(id, appId) }
        return true
    }

    /** The stage's Paste button: the device's clipboard becomes the server's, then ⌘V is pressed in the window. */
    fun pasteClipboard() {
        val windowId = stageWindowId ?: return
        val session = stageConnection?.session ?: return
        val bridge = clipboard ?: return
        // Reading a picture from the clipboard decodes and encodes it: off the main thread.
        viewModelScope.launch {
            withContext(Dispatchers.IO) {
                bridge.read()?.let { payload -> session.pasteClipboard(windowId, payload.text, payload.png) }
            }
        }
    }

    private fun pictureFailure(reason: String) = Pair(appContext?.getString(R.string.picture_not_taken).orEmpty(), reason)

    /** "Window Picture…": the server's lossless picture of the window on the stage (A-34). */
    fun requestWindowPicture() {
        val windowId = stageWindowId ?: return
        val connection = stageConnection ?: return
        val session = connection.session ?: return
        val window = snapshot?.windows?.onStage(windowId)
        val name = window?.title?.ifBlank { null } ?: window?.appName.orEmpty()
        val attempt = ++pictureAttempt
        // An earlier wait is over, also one of another server.
        pictureSession?.takeIf { it !== session }?.cancelPicture(attempt.toUInt())
        pictureSession = session
        isTakingPicture = true
        viewModelScope.launch {
            val requestId = withContext(Dispatchers.IO) { session.requestWindowPicture(windowId, name, attempt.toUInt()) }
            // Nothing was asked for (the server cannot take pictures, the window went): there is no answer to wait for. Not when
            // the user cancelled or asked again meanwhile: that wait is not this one's.
            if (requestId == 0u && attempt == pictureAttempt) {
                pictureSession = null
                isTakingPicture = false
                fileFailure = pictureFailure(PICTURE_DID_NOT_ARRIVE)
            }
        }
    }

    /** The picture waited for came, or why there is none: the wait is over. */
    private suspend fun finishPicture(result: PictureResult) {
        pictureSession = null
        isTakingPicture = false
        val attempt = pictureAttempt
        val data = result.png?.let { png -> withContext(Dispatchers.IO) { WindowPictureData.from(result.name, png) } }
        // Another picture was asked for while this one was decoded: that one is shown when it comes.
        if (attempt != pictureAttempt) return
        if (data != null) {
            picture = data
        } else {
            fileFailure = pictureFailure(result.error ?: PICTURE_DID_NOT_ARRIVE)
        }
    }

    /** The user stopped waiting: a picture that comes later is dropped (the transfer goes on, as on the iPad). */
    fun cancelPicture() {
        val attempt = ++pictureAttempt
        pictureSession?.cancelPicture(attempt.toUInt())
        pictureSession = null
        isTakingPicture = false
    }

    /** "Send Files…": the system's picker, for the window on the stage. */
    fun pickFilesToSend() {
        val windowId = stageWindowId ?: return
        val serverId = stageServerId ?: return
        filePickerTarget = serverId to windowId
        openFilePicker?.invoke()
    }

    /** The picker's answer: the documents are copied (off the main thread) and sent to the window they were picked for. */
    fun sendPickedFiles(uris: List<android.net.Uri>) {
        Log.i(TAG, "files: picker returned ${uris.size} document(s), target=$filePickerTarget")
        val (serverId, windowId) = filePickerTarget ?: return
        filePickerTarget = null
        val context = appContext ?: return
        val session = connections[serverId]?.session ?: return
        if (uris.isEmpty()) return
        viewModelScope.launch {
            val paths = withContext(Dispatchers.IO) { OutgoingFiles.stage(context, uris) }
            Log.i(TAG, "files: ${paths.size} copied, sending to window #$windowId")
            if (paths.isEmpty()) {
                fileFailure = Pair(context.getString(R.string.files_not_sent), "")
            } else {
                withContext(Dispatchers.IO) { session.sendFiles(windowId, paths) }
            }
        }
    }

    fun cancelTransfer(transferId: UInt) {
        val session = stageConnection?.session ?: return
        viewModelScope.launch(Dispatchers.IO) { session.cancelTransfer(transferId) }
    }

    /** "Save to Files…": asks the system where to put the picture. */
    fun savePicture() {
        val current = picture ?: return
        openPictureSaver?.invoke(current.fileName)
    }

    /** The place the user chose for the picture: the server's PNG is written there unchanged. */
    fun writePicture(uri: android.net.Uri) {
        val current = picture ?: return
        val context = appContext ?: return
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) {
                    context.contentResolver.openOutputStream(uri)?.use { it.write(current.png) } ?: throw java.io.IOException("cannot open")
                }
            } catch (error: Exception) {
                fileFailure = Pair(context.getString(R.string.picture_not_saved), error.localizedMessage.orEmpty())
            }
        }
    }

    /** Turns the notifications on or off; turning them on asks for the permission to show them. */
    fun setShowsRemoteNotifications(isOn: Boolean) {
        updateSettings { it.copy(showsRemoteNotifications = isOn) }
        if (isOn && notifier?.canPost() == false) {
            hasAskedForNotificationPermission = true
            requestNotificationPermission?.invoke()
        }
    }

    /**
     * The server closed a window: when it was on the stage, the stage goes away (the stream is gone), or goes back to the
     * window's parent when it was a child window on a stage of its own and the parent is open (A-65). A window and its
     * children close together, so every close since the last look is read.
     */
    private fun leaveClosedWindow(connection: ServerConnection, session: Session, current: Snapshot) {
        val seq = current.closedSeq
        val previous = connection.seenClosed
        connection.seenClosed = seq
        if (previous == null || previous == seq) return
        // One that was to go on the stage after Picture in Picture closed before that.
        if (current.closedWindows.any { it.seq > previous && it.windowId == connection.expectedNotificationWindow } &&
            connection.expectedNotificationWindow?.let { current.windows.isOpenOnStage(it) } == false
        ) connection.expectedNotificationWindow = null
        if (connection.serverId != stageServerId || controlsServerId != null) return
        val stage = stageWindowId ?: return
        val gone = current.closedWindows.firstOrNull { it.seq > previous && it.windowId == stage } ?: return
        resizeJob?.cancel()
        val parent = gone.parentWindowId?.takeIf { id -> current.windows.isOpenOnStage(id) }
        if (parent == null || stageHold.isHeld) {
            setStage(null)
            // Picture in Picture ends with its window; the parent is on the stage when the app is back.
            if (parent != null && connection.expectedNotificationWindow == null) connection.expectedNotificationWindow = parent
        } else {
            setStage(parent, connection.serverId)
            session.showWindow(parent)
        }
    }

    fun openWhenListed(appNamePart: String?) {
        openWhenListed = appNamePart?.takeIf { it.isNotBlank() }
    }

    private fun openMatchingWindow(session: Session, current: Snapshot) {
        val part = openWhenListed ?: return
        val window = current.windows.firstOrNull { it.windowId.toString() == part }
            ?: current.windows.firstOrNull { it.appName.contains(part, ignoreCase = true) && !it.isMinimized }
            ?: return
        openWhenListed = null
        Log.i(TAG, "opening window #${window.windowId} of ${window.appName}")
        setStage(window.stageId)
        session.setKeepsSizeByDefault(keepsWindowSize)
        session.openWindow(window.stageId)
    }

    private var listedApps = false

    /** The apps that have windows, once (names only), so that a test run can choose one for `--es open`. */
    private fun logAppsOnce(current: Snapshot) {
        if (listedApps || current.windows.isEmpty()) return
        listedApps = true
        Log.i(TAG, "apps with windows: " + current.windows.map { it.appName }.distinct().joinToString(", "))
        // Ids too, so that a test can open one by `--es open <id>` (non-ASCII names do not survive `adb shell`).
        Log.i(TAG, "window ids: " + current.windows.joinToString(", ") { "${it.windowId}=${it.appName}${if (it.isMinimized) "(min)" else ""}" })
    }

    /** One line per change of the state or the counters, so that a test run can be read from logcat. */
    private fun log(current: Snapshot) {
        val video = current.video
        val line = buildString {
            append("state=${describe(current.state)}")
            if (current.serverName.isNotEmpty()) append(" server=${current.serverName}(${current.platform}) windows=${current.windows.size} apps=${current.appCount} virtualPad=${current.hasVirtualGamepad}")
            video.stream?.let {
                val seconds = video.elapsedMs.toDouble() / 1000.0
                val fps = if (seconds > 0) video.frames.toDouble() / seconds else 0.0
                val mbps = if (seconds > 0) video.bytes.toDouble() * 8 / 1e6 / seconds else 0.0
                append(" stream=[$it] frames=${video.frames} key=${video.keyFrames} fps=${"%.1f".format(fps)} mbps=${"%.2f".format(mbps)}")
            }
            val decoder = current.decoder
            if (decoder.decoderName != null || decoder.queued > 0uL) {
                append(" decoder=${decoder.decoderName} surface=${decoder.hasSurface} queued=${decoder.queued} rendered=${decoder.rendered}")
                append(" firstPictureMs=${decoder.firstPictureMs?.let { "%.0f".format(it) } ?: "-"} resets=${decoder.resets} keyReq=${decoder.keyFrameRequests} idleFlush=${decoder.idleFlushes} decodeMs=${"%.1f".format(decoder.averageDecodeMs)}/${"%.1f".format(decoder.maxDecodeMs)}")
                decoder.lastError?.let { append(" decoderError=$it") }
            }
            val audio = current.audio
            if (audio.format != null) {
                current.serverStream?.let { append(" encoder=[sent=${it.sentFrames} skipped=${it.skippedFrames} captured=${it.capturedFrames} avg=${"%.1f".format(it.averageEncodeMs)}ms max=${"%.1f".format(it.maxEncodeMs)}ms rtt=${it.baseRoundTripMs?.let { rtt -> "%.0f".format(rtt) } ?: "-"}ms queue=${it.queueDelayMs?.let { delay -> "%.0f".format(delay) } ?: "-"}ms ${it.pixelWidth}x${it.pixelHeight}]") }
                append(" audio=[${audio.format}] ${audio.stream ?: "no stream"} packets=${audio.packets} lost=${audio.lostPackets}")
                append(" queuedMs=${"%.0f".format(audio.queuedMs)} playing=${audio.isPlaying} callbacks=${audio.callbacks}/${audio.contendedCallbacks}waited underruns=${audio.underruns} restarts=${audio.restarts}")
                audio.lastError?.let { append(" audioError=$it") }
            }
            current.lastError?.let { append(" error=$it") }
            if (current.transfers.isNotEmpty()) append(" transfers=" + current.transfers.joinToString(",") { "#${it.windowId}:${it.state}:${it.doneBytes}/${it.totalBytes}${if (it.detail.isNotEmpty()) "(" + it.detail + ")" else ""}" })
            if (current.cursorRevision > 0u) append(" cursorRev=${current.cursorRevision}")
            if (current.dialogs.isNotEmpty()) append(" dialogs=" + current.dialogs.joinToString(",") { "#${it.windowId}<-#${it.parentWindowId}" })
        }
        // A change of anything but the counters is logged at once; the counters at most once a second.
        val stable = line.replace(Regex("frames=\\d+ key=\\d+ fps=[\\d.]+ mbps=[\\d.]+|queued=\\d+ rendered=\\d+ firstPictureMs=\\S+ resets=\\d+ keyReq=\\d+ idleFlush=\\d+ decodeMs=[\\d./]+|packets=\\d+ lost=\\d+ queuedMs=\\d+ playing=\\w+ callbacks=\\d+/\\d+waited underruns=-?\\d+ restarts=\\d+"), "")
        val now = System.nanoTime()
        if (stable != lastStable || (line != lastLine && now - lastLoggedAt >= 1_000_000_000L)) {
            lastStable = stable
            lastLine = line
            lastLoggedAt = now
            Log.i(TAG, line)
        }
    }

    fun connect(host: String, port: Int, code: String, deviceName: String, displayScale: Double, preferredLanguages: List<String>, usesHevc: Boolean = true, audio: String? = null) {
        val serverId = "$host:$port"
        // The same server again (its pairing code changed, or it was dropped): the old connection goes.
        disconnect(serverId)
        val connection = ServerConnection(serverId, when (audio) {
            null -> null
            "0" -> SoundMode.OFF
            "all" -> SoundMode.ENTIRE_COMPUTER
            else -> SoundMode.VIEWED_APPS
        })
        connections[serverId] = connection
        viewedServerId = serverId
        val listener = object : SessionListener {
            override fun changed() {
                refresh.trySend(Unit)
            }

            override fun pointerMoved() = readRemotePointers(connection)
        }
        viewModelScope.launch {
            val decoderSizeLimit = decoderSizeLimit()
            Log.i(TAG, "decoder size limit: ${decoderSizeLimit?.let { "${it.first}x${it.second}" } ?: "unknown"}")
            val config = SessionConfig(
                host = host,
                port = port.toUShort(),
                pairingCode = code,
                deviceName = deviceName,
                displayScale = displayScale,
                preferredLanguages = preferredLanguages,
                supportsHevc = usesHevc && supportsHevc(),
                maxVideoWidth = decoderSizeLimit?.first,
                maxVideoHeight = decoderSizeLimit?.second,
                // The saved sound; a debug launch's `audio=0|all` wins for that run.
                playsAudio = if (audio != null) audio != "0" else settings?.sound != SoundMode.OFF,
                playsEntireComputer = if (audio != null) audio == "all" else settings?.sound == SoundMode.ENTIRE_COMPUTER,
                dataDirectory = dataDirectory,
            )
            val session = withContext(Dispatchers.IO) { Session(config, listener, library, settingsStore) }
            // Disconnected while it was being made: nobody wants it.
            if (connections[serverId] !== connection) {
                withContext(Dispatchers.IO) { session.stop() }
                return@launch
            }
            connection.session = session
            // The app was left while it was being made.
            if (wasNothingWatched) viewModelScope.launch(watchDispatcher) { session.setAppInBackground(true) }
            // Settings may have changed while the session was being constructed.
            settings?.let { session.applySettings(it.copy(sound = connection.soundOverride ?: it.sound)) }
            // A tap on a notification that started this connection (the app was gone): the server is asked once it is up.
            pendingNotificationOpens.remove(serverId)?.let { (id, appId) ->
                withContext(Dispatchers.IO) { session.openNotification(id, appId) }
            }
            refresh.trySend(Unit)
        }
    }

    fun openWindow(windowId: UInt) = enterStage(windowId)

    // MARK: The remote app's menus and the stage's chrome (A-14)

    /**
     * Shows another window on the stage: the one on it stays open (as on the iPad), the other is put on the stage. The window
     * may be on another server: that server's session takes the stage's picture, and the one it leaves goes to the background.
     */
    /** Puts the window on the stage; `first` runs before its opening on the same coroutine. False when nothing changed. */
    fun switchStage(serverId: String, windowId: UInt, from: UInt? = stageWindowId, first: (() -> Unit)? = null): Boolean {
        if (serverId == stageServerId && windowId == stageWindowId) return false
        val target = connections[serverId]?.session ?: return false
        val previousSession = stageConnection?.session
        val isSameServer = serverId == stageServerId
        from?.let { previousSession?.releaseKeys(it) }
        setStage(windowId, serverId)
        resizeJob?.cancel()
        target.setKeepsSizeByDefault(keepsWindowSize)
        viewModelScope.launch(stageDispatcher) {
            first?.invoke()
            if (from != null) previousSession?.detachPad(from)
            // Another server's stage is no longer shown: its windows go to the background.
            if (!isSameServer) previousSession?.setStageVisible(false)
            target.openWindow(windowId)
            // The stage did not change size, so nothing asks for the window to fit it: ask here (fit mode only).
            if (!keepsWindowSize) lastStageSizeDp?.let { (width, height) -> target.resizeWindow(windowId, width.toDouble(), height.toDouble()) }
        }
        return true
    }

    /** Asks the server for the menu bar of the window on the stage (Mac servers). */
    fun requestMenuBar() {
        val windowId = stageWindowId ?: return
        session?.requestMenuBar(windowId)
    }

    /** Whether the window on the stage has a menu bar to show. */
    fun hasMenu(): Boolean = stageWindowId?.let { session?.hasMenu(it) } == true

    fun menuEntries(path: List<MenuStep>): List<MenuEntry> = stageWindowId?.let { session?.menuEntries(it, path) }.orEmpty()

    /** A menu was opened: the server reads it again. */
    fun refreshMenu(path: List<MenuStep>) {
        val windowId = stageWindowId ?: return
        session?.refreshMenu(windowId, path)
    }

    fun pressMenuItem(path: List<MenuStep>) {
        val windowId = stageWindowId ?: return
        session?.pressMenuItem(windowId, path)
    }

    // MARK: The server's windows and apps (A-13)

    /** Asks the server for its windows and apps again. */
    fun refreshWindows() {
        val current = session ?: return
        viewModelScope.launch(Dispatchers.IO) { current.refresh() }
    }

    /** Opens an app on the server (or reopens it); its window comes with the next list. */
    fun launchApp(appId: String) {
        val current = session ?: return
        // The window it opens with is made by the connection: it follows the saved window size mode.
        current.setKeepsSizeByDefault(keepsWindowSize)
        viewModelScope.launch(Dispatchers.IO) { current.launchApp(appId) }
    }

    fun quitApp(appId: String) {
        val current = session ?: return
        viewModelScope.launch(Dispatchers.IO) { current.quitApp(appId) }
    }

    /** Presses the close button of a window on the remote machine. */
    fun closeFromButton(windowId: UInt, forced: Boolean) {
        // Also a window the server cannot send input to, once its message is dismissed: the close the server posts reaches an
        // elevated window (W-45; checked on windows-pc 2026-12-04, which undid review R10).
        val reachable = snapshot?.state is ConnectionState.Connected && snapshot?.windowStatuses?.none { it.windowId == windowId } == true
        // Closing on the remote side is the whole action: the window leaves the stage when the server reports that it is
        // gone (an app may ask to save first, and that dialog has to stay reachable). Stopping to view it as well would end
        // the stream before the dialog shows, and a stop that runs first drops the window's key, so the close is never sent.
        if (closeButtonClosesRemote(settings?.closesRemoteWindow == true, reachable, forced)) {
            // A dialog is no window of the list, and its ID is the server's.
            val remoteId = snapshot?.windows?.remoteId(windowId) ?: windowId.takeIf { id -> snapshot?.dialogs?.any { it.windowId == id } == true }
            remoteId?.let(::closeRemote)
        } else {
            stopViewing(windowId)
        }
    }

    fun minimizeRemote(windowId: UInt) {
        stopViewing(windowId, minimizesRemote = true)
    }

    /** [remoteId] is the server's ID of the window (`WindowSummary.remoteId`). */
    fun closeRemote(remoteId: UInt) {
        val current = session ?: return
        viewModelScope.launch(Dispatchers.IO) { current.closeRemote(remoteId) }
    }

    /** The JPEG of a window's thumbnail (call off the main thread), or null while there is none. */
    fun thumbnailOf(windowId: UInt): ByteArray? = session?.thumbnail(windowId)

    /** The PNG of an app's icon (call off the main thread), or null while there is none. */
    fun iconOf(appId: String): ByteArray? = session?.appIcon(appId)

    // MARK: Game controller (Phase 3). A server with a virtual controller (Windows) gets the pad's state as a pad, any
    // other (Mac) gets keys and mouse buttons by the pad's profile (A-08): Rust decides, from the server's capabilities.

    // Each controller keeps its own buttons and axes, by the device that sent them, and Rust makes one pad of them for the
    // server after each one's dead zone (`pad::merged_values`, as the iPad's `GamepadMonitor` and the Windows client do,
    // A-57): a button held on any is held, a stick or a trigger is the one pushed furthest. A controller that is unplugged
    // lets go of what it held (A-31).
    private val padKeysByDevice = HashMap<Int, HashSet<Int>>()
    private val padAxesByDevice = HashMap<Int, FloatArray>()
    private var exitChord: kotlinx.coroutines.Job? = null

    /** The buttons held on any controller. */
    private fun mergedPadKeys(): Set<Int> = padKeysByDevice.values.flatMapTo(HashSet()) { it }

    /** Each controller as Android reports it, unmerged (the on-screen pad goes on its own: `pushPad`). */
    private fun padsByDevice(): List<AndroidPad> = (padKeysByDevice.keys + padAxesByDevice.keys).filter { it != VIRTUAL_PAD_DEVICE_ID }.map { device ->
        val keys = padKeysByDevice[device].orEmpty().toList()
        val axes = padAxesByDevice[device] ?: FloatArray(PAD_AXIS_COUNT)
        AndroidPad(keys, axes[0], axes[1], axes[2], axes[3], axes[4], axes[5], axes[6], axes[7])
    }

    /** A controller button went down or up (`KeyEvent.KEYCODE_BUTTON_*`, `KeyEvent.KEYCODE_DPAD_*`) on device [deviceId]. */
    fun padKey(deviceId: Int, keyCode: Int, isDown: Boolean) {
        val keys = padKeysByDevice.getOrPut(deviceId) { HashSet() }
        if (isDown) keys.add(keyCode) else keys.remove(keyCode)
        watchExitChord()
        pushPad()
    }

    /** The axes (sticks, hat, triggers) of controller [deviceId] changed. */
    fun padMotion(deviceId: Int, leftX: Float, leftY: Float, rightX: Float, rightY: Float, hatX: Float, hatY: Float, left: Float, right: Float) {
        padAxesByDevice[deviceId] = floatArrayOf(leftX, leftY, rightX, rightY, hatX, hatY, left, right)
        pushPad()
    }

    /** Controller [deviceId] was unplugged: what it held is let go. */
    fun padDeviceRemoved(deviceId: Int) {
        val had = padKeysByDevice.remove(deviceId) != null || padAxesByDevice.remove(deviceId) != null
        if (!had) return
        watchExitChord()
        pushPad()
    }

    /** Everything is let go (the app lost the focus: an "up" may never come). */
    fun resetPad() {
        releaseKeys()
        padKeysByDevice.clear()
        padAxesByDevice.clear()
        virtualLeft = EMPTY_VIRTUAL_PAD_PRESS
        virtualRight = EMPTY_VIRTUAL_PAD_PRESS
        exitChord?.cancel()
        pushPad()
    }

    private fun pushPad() {
        val windowId = stageWindowId ?: return
        session?.sendPads(windowId, (paletteApp ?: stageApp())?.first.orEmpty(), padsByDevice(), listOf(virtualLeft, virtualRight))
    }

    // The on-screen pad is one more source among those merged (A-38, A-58): its two groups are kept apart and go to Rust as
    // they are, apart from the controllers, so that its sticks get no controller's dead zone on top of their own. Its keys
    // also count for the exit chord, as a device of their own.
    private var virtualLeft = EMPTY_VIRTUAL_PAD_PRESS
    private var virtualRight = EMPTY_VIRTUAL_PAD_PRESS

    private fun applyVirtualPad() {
        val keys = padKeysByDevice.getOrPut(VIRTUAL_PAD_DEVICE_ID) { HashSet() }
        keys.clear()
        keys.addAll(virtualLeft.keyCodes)
        keys.addAll(virtualRight.keyCodes)
        watchExitChord()
        pushPad()
    }

    /** What a group of the on-screen pad presses now. */
    fun virtualPadPressed(isLeft: Boolean, press: uniffi.dm_android.VirtualPadPress) {
        if (isLeft) virtualLeft = press else virtualRight = press
        applyVirtualPad()
    }

    /** The pad appeared: the server sees a controller at once, before the first press. */
    fun virtualPadShown() = applyVirtualPad()

    /** The pad went away: nothing of it is pressed. */
    fun virtualPadHidden() {
        virtualLeft = EMPTY_VIRTUAL_PAD_PRESS
        virtualRight = virtualLeft
        padKeysByDevice.remove(VIRTUAL_PAD_DEVICE_ID)
        watchExitChord()
        pushPad()
    }

    /** B is "back" for the system and the stage takes the controller: Select and Start held together leave the stage. */
    private fun watchExitChord() {
        exitChord?.cancel()
        val keys = mergedPadKeys()
        if (!isOnStage || KEYCODE_BUTTON_SELECT !in keys || KEYCODE_BUTTON_START !in keys) return
        exitChord = viewModelScope.launch {
            kotlinx.coroutines.delay(EXIT_CHORD_MILLIS)
            val held = mergedPadKeys()
            if (KEYCODE_BUTTON_SELECT in held && KEYCODE_BUTTON_START in held) {
                if (controlsServerId != null) leaveControlsOnly() else leaveStage()
            }
        }
    }

    /** The app is in front again (A-06): connections that dropped while it was away are made again at once. */
    fun onForeground() {
        writePendingClipboard()
        isAppStopped = false
        val sessions = connections.values.mapNotNull { it.session }
        viewModelScope.launch(watchDispatcher) { sessions.forEach { it.reconnectNow() } }
        updateWatching()
        updateStageHold()
    }

    /** The app is no longer on screen: the servers stop sending frames of every window until it is back. */
    fun onBackground() {
        isAppStopped = true
        updateWatching()
    }

    /** The password is sent as it is and not kept anywhere. */
    fun unlock(password: String) {
        val current = session ?: return
        viewModelScope.launch(Dispatchers.IO) { current.unlock(password) }
    }

    /** The button of the message over a window: OK (W-45: the server cannot send it input) keeps the message away while
     *  the window is open; Open Entire Screen opens the entire screen that shows a system dialog (M-21) or the lock
     *  screen (M-20). */
    fun statusAction(windowId: UInt) {
        val current = session ?: return
        // Open Entire Screen: the screen that opens, or comes forward when it is open, goes on the stage whatever is there.
        val shown = snapshot
        if (controlsServerId == null && shown?.windowStatuses?.firstOrNull { it.windowId == windowId }?.canOpenDisplay == true) {
            connections.values.firstOrNull { it.session === current }?.expectedDisplayWindow = shown.statusDisplayWindow
        }
        viewModelScope.launch(Dispatchers.IO) { current.statusAction(windowId) }
    }

    /** The user agrees to control administrator windows and User Account Control prompts of the server in use, or of
     *  [serverId], until the connection ends, or takes it back (W-136). */
    fun setElevatedInput(isEnabled: Boolean, serverId: String? = null) {
        val target = (if (serverId == null) session else connections[serverId]?.session) ?: return
        viewModelScope.launch(Dispatchers.IO) { target.setElevatedInput(isEnabled) }
    }

    /** The stage's surface, and the session that draws on it (the stage's: another server's takes it over with the stage). */
    private var stageSurface: android.view.Surface? = null
    private var surfaceJob: kotlinx.coroutines.Job? = null
    private val surfaceHandoff = SurfaceHandoff<Session, android.view.Surface>(
        target = { (if (stageSurface != null) stageConnection?.session else null) to stageSurface },
        // detachWindow waits for the decoder's release; keep that wait off the UI thread.
        release = { previous -> withContext(Dispatchers.IO) { previous.detachWindow() } },
        // `attachWindow` takes the reference over, even when it fails: each session gets its own.
        attach = { wanted, surface -> wanted.attachWindow(NativeBridge.windowFromSurface(surface).toULong()) },
    )

    /** The stage's surface exists: the Rust decoder of the stage's session draws on it from the next key frame. */
    fun attachSurface(surface: android.view.Surface) {
        stageSurface = surface
        syncSurface()
    }

    /** The stage's surface is gone. */
    fun detachSurface() {
        stageSurface = null
        syncSurface()
    }

    /** Hands the surface to the session of the stage's server, and takes it from the one that had it. */
    private fun syncSurface() {
        if (surfaceJob?.isActive == true) return
        surfaceJob = viewModelScope.launch { surfaceHandoff.sync() }
    }

    /** Ends one server's connection; its window leaves the stage and its screen the front. */
    fun disconnect(serverId: String) {
        val connection = connections.remove(serverId) ?: return
        if (controlsServerId == serverId) {
            controlsServerId = null
            controlsOriginWindowId = null
        }
        if (stageServerId == serverId) setStage(null)
        // Their session ends with the connection: the widgets and the picker of the server go too.
        if (widgetOverlayServerId == serverId) widgetOverlayServerId = null
        if (widgetPickerServerId == serverId) widgetPickerServerId = null
        // The server being viewed stays viewed: with two panes its screen goes on showing, with the way to connect again.
        val current = connection.session ?: return
        connection.session = null
        viewModelScope.launch(Dispatchers.IO) { current.stop() }
    }

    /** Ends every connection. */
    fun disconnectAll() {
        connections.keys.toList().forEach(::disconnect)
    }

    override fun onCleared() {
        connections.values.forEach { it.session?.stop() }
        connections.clear()
    }

    companion object {
        const val TAG = "DeskMelt"
        private const val PICTURE_DID_NOT_ARRIVE = "The picture did not arrive."
        private const val PAD_AXIS_COUNT = 8
        private const val KEYCODE_BUTTON_START = 108
        private const val KEYCODE_BUTTON_SELECT = 109
        private const val EXIT_CHORD_MILLIS = 1000L

        /**
         * The largest picture, in pixels, that the decoders of this device take (A-40): the smaller of the HEVC and the
         * H.264 decoder's, since the server picks either. The servers fit every stream's video into it (G-59), where a
         * Qualcomm SM6225 decoder fails on anything above 1920x1088. The decoder is the first one listed for the type, the
         * one `MediaCodec.createDecoderByType` opens (a secure-only one is not picked); a software decoder's smaller limit
         * counts when it is the one that opens. Null when the device reports nothing.
         */
        fun decoderSizeLimit(): Pair<Int, Int>? {
            val infos = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
            var width = Int.MAX_VALUE
            var height = Int.MAX_VALUE
            var isKnown = false
            for (mime in listOf("video/hevc", "video/avc")) {
                val info = infos.firstOrNull { codec ->
                    !codec.isEncoder && !codec.name.endsWith(".secure") &&
                        codec.supportedTypes.any { it.equals(mime, ignoreCase = true) }
                } ?: continue
                val video = try {
                    info.getCapabilitiesForType(mime).videoCapabilities
                } catch (_: IllegalArgumentException) {
                    null
                } ?: continue
                val maxWidth = video.supportedWidths.upper
                // The tallest picture at that width; the widest and the tallest need not be possible together.
                val maxHeight = try {
                    video.getSupportedHeightsFor(maxWidth).upper
                } catch (_: IllegalArgumentException) {
                    video.supportedHeights.upper
                }
                width = minOf(width, maxWidth)
                height = minOf(height, maxHeight)
                isKnown = true
            }
            return if (isKnown && width >= 2 && height >= 2) Pair(width, height) else null
        }

        /** Whether a hardware or software decoder for HEVC exists (S-A3 will pick the decoder itself). */
        fun supportsHevc(): Boolean =
            MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.any { info ->
                !info.isEncoder && info.supportedTypes.any { it.equals("video/hevc", ignoreCase = true) }
            }
    }
}

/**
 * The text a key event types, or null for a key that types none (Return, Tab, Backspace, the arrows, a dead key) or is a
 * shortcut (Ctrl or Meta held).
 */
internal fun printableText(event: android.view.KeyEvent): String? {
    if (event.isCtrlPressed || event.isMetaPressed) return null
    val character = event.unicodeChar
    if (character == 0 || character and android.view.KeyCharacterMap.COMBINING_ACCENT != 0) return null
    if (character < 0x20 || character == 0x7F) return null
    return String(Character.toChars(character))
}

/** The keyboard "Identify Keyboard" is up for (A-47). */
data class KeyboardIdentificationRequest(val descriptor: String, val name: String, val isAutomatic: Boolean)

/** An attached keyboard that "Identify Keyboard" can be asked about, and what it found (null: never asked). */
data class AttachedKeyboard(val descriptor: String, val name: String, val result: KeyboardIdentified?)

/** A remote app as the key palette remembers it (`paletteAppKey`) and its name. */
data class AppTarget(val key: String, val name: String)
