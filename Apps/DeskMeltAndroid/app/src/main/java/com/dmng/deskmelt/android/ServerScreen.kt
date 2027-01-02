package com.dmng.deskmelt.android

import android.graphics.BitmapFactory
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.ui.unit.DpSize
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.clickable
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Link
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.SettingsRemote
import androidx.compose.material.icons.filled.SwapVert
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.TextButton
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import kotlin.math.roundToInt
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Apps
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Monitor
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Window
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.dm_android.AppSort
import uniffi.dm_android.AppSummary
import uniffi.dm_android.ConnectionState
import uniffi.dm_android.ServerKind
import uniffi.dm_android.SavedServerEntry
import uniffi.dm_android.Snapshot
import uniffi.dm_android.WindowSort
import uniffi.dm_android.WindowSummary

/**
 * One server (A-05, A-13, A-21), laid out like the iPad's `ServerDetailView`: a bar with the name and the settings, a header
 * card with the state and the actions, the lock banner, the apps to open (tiles with their icons), and the server's windows
 * as cards with their thumbnails; both lists can be searched and sorted (the order is kept in the settings), and the size of
 * the cards is a slider that is kept too.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ServerScreen(model: ClientViewModel, isInTwoPane: Boolean = false, onConnect: (SavedServerEntry) -> Unit = {}) {
    val snapshot = model.snapshot
    // What is known of the server without a connection (it was disconnected, or the connection failed).
    val entry = model.savedServers.firstOrNull { it.id == model.viewedServerId }
    var query by rememberSaveable { mutableStateOf("") }
    var isUnlocking by rememberSaveable { mutableStateOf(false) }
    val settings = model.settings
    // The slider moves the cards while it is dragged; the choice is kept when the finger lifts.
    var cardScale by remember(settings?.windowCardScale) { mutableDoubleStateOf(settings?.windowCardScale ?: 1.0) }
    val words = query.trim()
    // A child window known only from its stream (a settings window on a stage of its own) has no card: the switcher lists it.
    val windows = snapshot?.windows.orEmpty().filter { it.isListed && (words.isEmpty() || it.title.contains(words, true) || it.appName.contains(words, true)) }
    val apps = snapshot?.apps.orEmpty().filter { words.isEmpty() || it.name.contains(words, true) }
    val isConnected = snapshot?.state is ConnectionState.Connected
    val serverName = snapshot?.serverName?.ifEmpty { null } ?: entry?.name ?: "…"
    Column(modifier = Modifier.fillMaxSize()) {
        // In two panes the list is beside this screen: there is nothing to go back to.
        ScreenTopBar(title = serverName, onBack = if (isInTwoPane) null else ({ model.leaveToList() })) { StageAndSettingsButtons(model) }
        BoxWithConstraints(modifier = Modifier.weight(1f).fillMaxWidth()) {
            // As the iPad: cards at least 200 pt wide times the size, and never wider than the screen.
            val cardMinimum = minOf((200 * cardScale).dp, maxWidth - 32.dp)
            LazyVerticalGrid(
                columns = GridCells.Adaptive(minSize = cardMinimum),
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 24.dp),
                horizontalArrangement = Arrangement.spacedBy(20.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp),
            ) {
                item(span = { GridItemSpan(maxLineSpan) }) { ServerHeader(model, snapshot, entry, onConnect) }
                model.viewedServerId?.takeIf { isConnected }?.let { serverId ->
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        Box {
                            OutlinedButton(onClick = { model.startControlsOnly(serverId) }) {
                                Icon(Icons.Filled.SettingsRemote, contentDescription = null, modifier = Modifier.size(20.dp))
                                Spacer(Modifier.width(8.dp))
                                Text(stringResource(R.string.controls_only))
                            }
                        }
                    }
                }
                if (snapshot == null) return@LazyVerticalGrid
                if (snapshot.isScreenLocked || snapshot.isSessionInactive) {
                    item(span = { GridItemSpan(maxLineSpan) }) { LockBanner(snapshot, onUnlock = { isUnlocking = true }) }
                }
                val failure = (snapshot.state as? ConnectionState.Failed)?.reason
                val error = snapshot.lastError ?: failure
                if (error != null) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        ErrorRow(error, onDismiss = if (snapshot.lastError != null) ({ model.clearError() }) else null)
                    }
                }
                item(span = { GridItemSpan(maxLineSpan) }) { SearchField(query) { query = it } }
                if (isConnected && apps.isNotEmpty()) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        SectionHeader(stringResource(R.string.apps_title)) {
                            SortMenu(
                                options = listOf(
                                    AppSort.REGISTERED to stringResource(R.string.sort_registered),
                                    AppSort.APP_NAME to stringResource(R.string.sort_app_name),
                                    AppSort.LAST_OPENED to stringResource(R.string.sort_last_opened),
                                ),
                                selected = settings?.appSort,
                                onSelect = { sort -> model.updateSettings { it.copy(appSort = sort) } },
                            )
                        }
                    }
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            items(apps, key = { it.appId }) { app -> AppTile(model, app) }
                        }
                    }
                }
                val viewedServerId = model.viewedServerId
                if (isConnected && snapshot.supportsWidgets && viewedServerId != null) {
                    item(span = { GridItemSpan(maxLineSpan) }) { WidgetSection(model, viewedServerId) }
                }
                if (isConnected) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Spacer(Modifier.weight(1f))
                            val brand = MaterialTheme.brand.brand
                            val cardSizeLabel = stringResource(R.string.card_size)
                            val sliderColors = SliderDefaults.colors(
                                thumbColor = Color.White,
                                activeTrackColor = brand,
                                inactiveTrackColor = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.16f),
                            )
                            val sliderInteraction = remember { MutableInteractionSource() }
                            // A round white thumb on a plain track, as the iPad's slider (not Material's bar and end dot).
                            Slider(
                                value = cardScale.toFloat(),
                                onValueChange = { cardScale = (it * 20).roundToInt() / 20.0 },
                                onValueChangeFinished = { model.updateSettings { it.copy(windowCardScale = cardScale) } },
                                valueRange = 0.5f..2f,
                                colors = sliderColors,
                                interactionSource = sliderInteraction,
                                thumb = { SliderDefaults.Thumb(sliderInteraction, colors = sliderColors, thumbSize = DpSize(28.dp, 28.dp)) },
                                track = { state ->
                                    SliderDefaults.Track(state, colors = sliderColors, thumbTrackGapSize = 0.dp, drawStopIndicator = null)
                                },
                                modifier = Modifier.width(140.dp).semantics { contentDescription = cardSizeLabel },
                            )
                            SortMenu(
                                options = listOf(
                                    WindowSort.APP_NAME to stringResource(R.string.sort_app_name),
                                    WindowSort.WINDOW_NAME to stringResource(R.string.sort_window_name),
                                    WindowSort.LAST_OPENED to stringResource(R.string.sort_last_opened),
                                ),
                                selected = settings?.windowSort,
                                onSelect = { sort -> model.updateSettings { it.copy(windowSort = sort) } },
                            )
                        }
                    }
                }
                if (!isConnected) {
                    // Connecting, or connecting again: an empty list would look like "no windows".
                    if (snapshot.state is ConnectionState.Connecting || snapshot.state is ConnectionState.Reconnecting) {
                        item(span = { GridItemSpan(maxLineSpan) }) {
                            val text = (snapshot.state as? ConnectionState.Reconnecting)?.let { stringResource(R.string.reconnecting_progress, it.attempt.toInt()) }
                                ?: stringResource(R.string.state_connecting)
                            ProgressNote(text, modifier = Modifier.padding(top = 40.dp))
                        }
                    }
                } else if (snapshot.windows.isEmpty() && snapshot.isLoadingWindows) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        ProgressNote(stringResource(R.string.loading_windows), modifier = Modifier.heightIn(min = 120.dp))
                    }
                } else if (snapshot.windows.isEmpty()) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        ContentUnavailable(Icons.Filled.Window, stringResource(R.string.no_windows_title), stringResource(R.string.no_windows_hint))
                    }
                } else if (windows.isEmpty()) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        ContentUnavailable(Icons.Filled.Search, stringResource(R.string.no_results_for, words), null)
                    }
                }
                items(windows, key = { it.windowId.toString() }) { window -> WindowCard(model, window) }
            }
            // The screen's hint (G-80): once the server lists windows or apps, what it explains is there to try.
            val listsSomething = isConnected && (snapshot.windows.isNotEmpty() || snapshot.apps.isNotEmpty())
            LaunchedEffect(listsSomething, model.isWelcomeShown) {
                if (listsSomething && !model.isWelcomeShown) model.offerServerHint()
            }
            model.serverHint?.let { hint ->
                HintCard(hint, onShowShortcuts = null, onDismiss = { model.dismissServerHint() },
                    modifier = Modifier.align(Alignment.TopCenter).padding(16.dp))
            }
        }
    }
    if (isUnlocking) {
        UnlockDialog(serverName = serverName, onUnlock = { model.unlock(it) }, onDismiss = { isUnlocking = false })
    }
}

@Composable
private fun ServerHeader(model: ClientViewModel, snapshot: Snapshot?, entry: SavedServerEntry?, onConnect: (SavedServerEntry) -> Unit) {
    // The room the header has, not the screen's: in two panes the server's screen is only the right part of it.
    BoxWithConstraints(modifier = Modifier.fillMaxWidth()) {
        ServerHeaderCard(model, snapshot, entry, onConnect, isCompact = maxWidth < 600.dp)
    }
}

@Composable
private fun ServerHeaderCard(model: ClientViewModel, snapshot: Snapshot?, entry: SavedServerEntry?, onConnect: (SavedServerEntry) -> Unit, isCompact: Boolean) {
    val encoding = snapshot?.encoding?.takeIf { snapshot.state is ConnectionState.Connected }?.let {
        listOfNotNull(
            it.codec,
            if (it.isLowLatency) stringResource(R.string.low_latency) else null,
            if (it.isNativeScale) "Retina" else "1x",
        ).joinToString(" · ")
    }
    DeskMeltCard(modifier = Modifier.fillMaxWidth(), contentPadding = 20.dp) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            ServerIcon(snapshot?.platform ?: entry?.platform ?: ServerKind.UNKNOWN, size = 56.dp)
            Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        snapshot?.serverName?.ifEmpty { null } ?: entry?.name ?: "…",
                        style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                    if (snapshot != null) StatePill(snapshot.state, isLocked = snapshot.isScreenLocked) else StatePill(null)
                }
                model.connectedServerId?.let {
                    Text(
                        it,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.MiddleEllipsis,
                    )
                }
                if (encoding != null) {
                    Text(encoding, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                }
            }
            val state = snapshot?.state
            val canRefresh = state is ConnectionState.Connected
            // Not connected (never, ended, or failed): the way to connect. Otherwise refresh and disconnect.
            val canConnect = entry != null && (state == null || state is ConnectionState.Failed || state is ConnectionState.Closed)
            val brand = MaterialTheme.brand.brand
            if (canConnect && entry != null) {
                if (isCompact) {
                    IconButton(onClick = { onConnect(entry) }) {
                        Icon(Icons.Filled.Link, contentDescription = stringResource(R.string.connect), tint = brand)
                    }
                } else {
                    TextButton(onClick = { onConnect(entry) }) { Text(stringResource(R.string.connect)) }
                }
            } else if (isCompact) {
                // No room for words: two icons one above the other, so that the name and the address keep the width.
                Column {
                    IconButton(onClick = { model.refreshWindows() }, enabled = canRefresh) {
                        Icon(Icons.Filled.Refresh, contentDescription = stringResource(R.string.refresh), tint = if (canRefresh) brand else brand.copy(alpha = 0.4f))
                    }
                    IconButton(onClick = { model.leaveServer() }) {
                        Icon(Icons.Filled.Close, contentDescription = stringResource(R.string.disconnect), tint = brand)
                    }
                }
            } else {
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                    TextButton(onClick = { model.refreshWindows() }, enabled = canRefresh) {
                        Icon(Icons.Filled.Refresh, contentDescription = null, modifier = Modifier.size(18.dp))
                        Text(stringResource(R.string.refresh), modifier = Modifier.padding(start = 6.dp))
                    }
                    TextButton(onClick = { model.leaveServer() }) { Text(stringResource(R.string.disconnect)) }
                }
            }
        }
    }
}

/** A connection error with a way to dismiss it (`ServerDetailView`'s warning row). */
@Composable
private fun ErrorRow(text: String, onDismiss: (() -> Unit)?) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Icon(Icons.Filled.Warning, contentDescription = null, tint = MaterialTheme.brand.danger, modifier = Modifier.size(18.dp))
        Text(text, color = MaterialTheme.brand.danger, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f, fill = false))
        if (onDismiss != null) {
            Icon(
                Icons.Filled.Cancel,
                contentDescription = stringResource(R.string.dismiss),
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(22.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onDismiss),
            )
        }
    }
}

/** The search field of the iPad: a gray rounded field with a magnifier, and a clear button once something is typed. */
@Composable
private fun SearchField(query: String, onChange: (String) -> Unit) {
    BasicTextField(
        value = query,
        onValueChange = onChange,
        singleLine = true,
        textStyle = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
        cursorBrush = SolidColor(MaterialTheme.brand.brand),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(),
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 40.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant),
        decorationBox = { field ->
            Row(
                modifier = Modifier.padding(horizontal = 10.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Icon(Icons.Filled.Search, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(20.dp))
                Box(modifier = Modifier.weight(1f)) {
                    if (query.isEmpty()) {
                        Text(stringResource(R.string.search_prompt), style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    field()
                }
                if (query.isNotEmpty()) {
                    Icon(
                        Icons.Filled.Cancel,
                        contentDescription = stringResource(R.string.dismiss),
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.size(20.dp).clip(CircleShape).clickable(role = Role.Button) { onChange("") },
                    )
                }
            }
        },
    )
}

@Composable
private fun ProgressNote(text: String, modifier: Modifier = Modifier) {
    Row(
        modifier = modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CircularProgressIndicator(modifier = Modifier.size(20.dp), strokeWidth = 2.dp)
        Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun SectionHeader(title: String, trailing: @Composable () -> Unit) {
    Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
        trailing()
    }
}

/** The sort menu (`Menu` with the name of the order in use and the arrows): the options open below, the one in use checked. */
@Composable
private fun <T> SortMenu(options: List<Pair<T, String>>, selected: T?, onSelect: (T) -> Unit) {
    var isOpen by remember { mutableStateOf(false) }
    val brand = MaterialTheme.brand.brand
    Box {
        Row(
            modifier = Modifier
                .heightIn(min = 44.dp)
                .clip(BrandShapes.Medium)
                .clickable(role = Role.Button) { isOpen = true }
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(Icons.Filled.SwapVert, contentDescription = null, tint = brand, modifier = Modifier.size(20.dp))
            Text(options.firstOrNull { it.first == selected }?.second.orEmpty(), color = brand, style = MaterialTheme.typography.bodyLarge, maxLines = 1)
        }
        DropdownMenu(expanded = isOpen, onDismissRequest = { isOpen = false }) {
            options.forEach { (value, label) ->
                DropdownMenuItem(
                    text = { Text(label) },
                    leadingIcon = { if (value == selected) Icon(Icons.Filled.Check, contentDescription = null) else Box(Modifier.size(24.dp)) },
                    onClick = {
                        isOpen = false
                        onSelect(value)
                    },
                )
            }
        }
    }
}

/** An image decoded off the main thread; it is made again when [bytes] (the size of the data) changes. */
@Composable
private fun rememberRemoteImage(key: Any, bytes: Int, load: () -> ByteArray?): ImageBitmap? {
    val image by produceState<ImageBitmap?>(initialValue = null, key, bytes) {
        value = if (bytes == 0) {
            null
        } else {
            withContext(Dispatchers.IO) { load()?.let { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() } }
        }
    }
    return image
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun AppTile(model: ClientViewModel, app: AppSummary) {
    var isMenuOpen by remember { mutableStateOf(false) }
    val icon = rememberRemoteImage(app.appId, app.iconBytes.toInt()) { model.iconOf(app.appId) }
    Box {
        Column(
            modifier = Modifier
                .width(80.dp)
                .clip(BrandShapes.Large)
                // An app that is launching is not launched again by another tap; its menu stays.
                .combinedClickable(onClick = { if (!app.isLaunching) model.launchApp(app.appId) }, onLongClick = { isMenuOpen = true })
                .padding(4.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Box(modifier = Modifier.size(48.dp), contentAlignment = Alignment.Center) {
                if (icon != null) {
                    Image(icon, contentDescription = null, modifier = Modifier.size(48.dp).clip(RoundedCornerShape(11.dp)))
                } else {
                    Box(
                        Modifier.size(48.dp).clip(RoundedCornerShape(11.dp)).background(MaterialTheme.colorScheme.surfaceVariant),
                        contentAlignment = Alignment.Center,
                    ) { Icon(Icons.Filled.Apps, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant) }
                }
                if (app.isLaunching) CircularProgressIndicator(modifier = Modifier.size(24.dp), strokeWidth = 2.dp)
            }
            Text(app.name, style = MaterialTheme.typography.labelSmall, maxLines = 1)
            // A dot under the apps that are running.
            Box(
                Modifier
                    .size(4.dp)
                    .clip(CircleShape)
                    .background(if (app.isRunning) MaterialTheme.colorScheme.onSurfaceVariant else Color.Transparent),
            )
        }
        DropdownMenu(expanded = isMenuOpen, onDismissRequest = { isMenuOpen = false }) {
            DropdownMenuItem(
                text = { Text(stringResource(R.string.menu_open)) },
                enabled = !app.isLaunching,
                onClick = { isMenuOpen = false; model.launchApp(app.appId) },
            )
            if (app.isRunning) {
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.menu_quit_app, app.name), color = MaterialTheme.colorScheme.error) },
                    onClick = { isMenuOpen = false; model.quitApp(app.appId) },
                )
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun WindowCard(model: ClientViewModel, window: WindowSummary) {
    var isMenuOpen by remember { mutableStateOf(false) }
    val thumbnail = rememberRemoteImage(window.windowId, window.thumbnailBytes.toInt()) { model.thumbnailOf(window.windowId) }
    Box {
        DeskMeltCard(
            modifier = Modifier
                .fillMaxWidth()
                .clip(BrandShapes.Card)
                .combinedClickable(onClick = { model.enterStage(window.stageId) }, onLongClick = { isMenuOpen = true }),
            borderColor = if (window.isOpen) MaterialTheme.brand.brand.copy(alpha = 0.6f) else MaterialTheme.brand.cardBorder,
            borderWidth = if (window.isOpen) 1.5.dp else 1.dp,
            contentPadding = 10.dp,
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .aspectRatio(16f / 10f)
                    .clip(BrandShapes.Large)
                    .background(MaterialTheme.colorScheme.surfaceVariant),
                contentAlignment = Alignment.Center,
            ) {
                if (thumbnail != null) {
                    Image(thumbnail, contentDescription = null, contentScale = ContentScale.Fit, modifier = Modifier.fillMaxSize().padding(8.dp))
                } else {
                    Icon(
                        if (window.isDisplay) Icons.Filled.Monitor else Icons.Filled.Window,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.size(36.dp),
                    )
                }
                Row(modifier = Modifier.align(Alignment.TopEnd).padding(6.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (window.isMinimized) Badge(stringResource(R.string.window_minimized), isBrand = false)
                    if (window.isOpen) Badge(stringResource(R.string.open_window), isBrand = true)
                }
                if (window.isOpen) {
                    // As the iPad's card: a dark circle with the touches of a whole button.
                    IconButton(onClick = { model.stopViewing(window.stageId) }, modifier = Modifier.align(Alignment.TopStart)) {
                        Icon(
                            Icons.Filled.Close,
                            contentDescription = stringResource(R.string.menu_stop_viewing),
                            tint = Color.White,
                            modifier = Modifier.size(22.dp).background(Color.Black.copy(alpha = 0.65f), CircleShape).padding(4.dp),
                        )
                    }
                }
            }
            Column(modifier = Modifier.padding(top = 8.dp, start = 2.dp, end = 2.dp)) {
                Text(window.appName, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold, maxLines = 1)
                // A line even without a title, so that the cards of a row are as high as each other.
                Text(
                    window.title.ifBlank { " " },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                )
            }
        }
        DropdownMenu(expanded = isMenuOpen, onDismissRequest = { isMenuOpen = false }) {
            // As the iPad's card: Show (open here) / Restore and Open (minimized) / Open, then Stop Viewing for an open one.
            val openLabel = when {
                window.isMinimized -> R.string.menu_restore_open
                window.isOpen -> R.string.menu_show
                else -> R.string.menu_open
            }
            DropdownMenuItem(text = { Text(stringResource(openLabel)) }, onClick = { isMenuOpen = false; model.enterStage(window.stageId) })
            if (window.isOpen) {
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.menu_stop_viewing)) },
                    onClick = { isMenuOpen = false; model.stopViewing(window.stageId) },
                )
            }
            if (!window.isDisplay) {
                HorizontalDivider()
                // Also for a window the server cannot send input to (W-45): the close it posts reaches an elevated window.
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.menu_close_remote), color = MaterialTheme.colorScheme.error) },
                    onClick = { isMenuOpen = false; model.closeRemote(window.windowId) },
                )
                if (window.appId.isNotEmpty()) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.menu_quit_app, window.appName), color = MaterialTheme.colorScheme.error) },
                        onClick = { isMenuOpen = false; model.quitApp(window.appId) },
                    )
                }
            }
        }
    }
}

/** The small label on a card: "Minimized" in a plain capsule, "Open" in the brand gradient. */
@Composable
private fun Badge(text: String, isBrand: Boolean) {
    val background = if (isBrand) {
        Modifier.background(MaterialTheme.brand.gradient)
    } else {
        Modifier.background(MaterialTheme.colorScheme.surface.copy(alpha = 0.85f))
    }
    Text(
        text,
        style = MaterialTheme.typography.labelSmall,
        fontWeight = FontWeight.SemiBold,
        color = if (isBrand) Color.White else MaterialTheme.colorScheme.onSurface,
        modifier = Modifier.clip(RoundedCornerShape(50)).then(background).padding(horizontal = 8.dp, vertical = 3.dp),
    )
}

/**
 * The banner of a locked server (`LockBanner`): a warning strip with a lock, what it means and, where the server can type
 * into its lock screen, the button that asks for the password.
 */
@Composable
private fun LockBanner(snapshot: Snapshot, onUnlock: () -> Unit) {
    val remote = stringResource(platformNameRes(snapshot.platform))
    DeskMeltCard(modifier = Modifier.fillMaxWidth(), accent = MaterialTheme.brand.warning) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Icon(Icons.Filled.Lock, contentDescription = null, tint = MaterialTheme.brand.warning, modifier = Modifier.size(28.dp))
            Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(stringResource(R.string.lock_title, remote), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                Text(
                    if (snapshot.isSessionInactive) stringResource(R.string.session_inactive) else stringResource(if (snapshot.canUnlock) R.string.lock_detail_unlockable else R.string.lock_detail_at_computer),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (snapshot.canUnlock && !snapshot.isSessionInactive) BrandButton(onClick = onUnlock) { Text(stringResource(R.string.unlock_action)) }
        }
    }
}

/** `UnlockView`: asks for the login password of the locked server; it is typed into the lock screen and kept nowhere. */
@Composable
internal fun UnlockDialog(serverName: String, onUnlock: (String) -> Unit, onDismiss: () -> Unit) {
    var password by rememberSaveable { mutableStateOf("") }
    val submit = {
        if (password.isNotEmpty()) {
            onUnlock(password)
            password = ""
            onDismiss()
        }
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = {
            Box(
                modifier = Modifier.size(56.dp).clip(RoundedCornerShape(14.dp)).background(MaterialTheme.brand.gradient),
                contentAlignment = Alignment.Center,
            ) { Icon(Icons.Filled.Lock, contentDescription = null, tint = Color.White, modifier = Modifier.size(28.dp)) }
        },
        title = { Text(stringResource(R.string.unlock_title, serverName), textAlign = TextAlign.Center) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(
                    stringResource(R.string.unlock_hint),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
                OutlinedTextField(
                    password,
                    { password = it },
                    placeholder = { Text(stringResource(R.string.unlock_password)) },
                    singleLine = true,
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { submit() }),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = { BrandButton(onClick = { submit() }, enabled = password.isNotEmpty()) { Text(stringResource(R.string.unlock)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

