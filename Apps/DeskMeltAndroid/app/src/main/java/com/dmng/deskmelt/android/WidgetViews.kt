package com.dmng.deskmelt.android

import android.graphics.BitmapFactory
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.outlined.Circle
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.dm_android.WidgetFrame
import uniffi.dm_android.WidgetSummary
import uniffi.dm_android.widgetOverlayLayout

/** The widget's own rounded corner in its points (P-widget-overlay-layout's `CORNER_RADIUS`), for the picker's small tiles. */
private const val WIDGET_CORNER = 30.0

/**
 * The chosen desktop widgets of the stage's server over the stage (A-66, the iPad's I-61): pictures only, laid out by the
 * shared P-widget-overlay-layout. A tap anywhere, Back or Esc closes them; their pictures are asked for while this is up and
 * the app is in front.
 */
@Composable
fun WidgetOverlay(model: ClientViewModel) {
    val serverId = model.widgetOverlayServerId ?: return
    val snapshot = model.widgetSnapshotOf(serverId)
    BackHandler { model.closeWidgets() }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle, serverId) {
        // Only a start after a stop resumes (agy R23): an observer added to a started lifecycle gets ON_START at once,
        // which would show the widgets a second time.
        var isStopped = false
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_STOP -> { isStopped = true; model.pauseWidgets() }
                Lifecycle.Event.ON_START -> if (isStopped) { isStopped = false; model.resumeWidgets() }
                else -> Unit
            }
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    BoxWithConstraints(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.55f))
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { model.closeWidgets() },
        contentAlignment = Alignment.Center,
    ) {
        val widgets = snapshot?.widgets
        when {
            widgets == null || !widgets.isListed -> Card {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    CircularProgressIndicator(modifier = Modifier.size(24.dp))
                    Text(stringResource(R.string.widgets_loading))
                }
            }
            widgets.chosen.isEmpty() -> Card {
                Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(stringResource(R.string.widgets_none_on_server))
                    TextButton(onClick = { model.chooseWidgets(serverId, showsAfter = true) }) {
                        Text(stringResource(R.string.widgets_choose))
                    }
                }
            }
            else -> {
                val width = maxWidth.value.toDouble()
                val height = maxHeight.value.toDouble()
                val layout = remember(widgets.chosen.map { Triple(it.windowId, it.width, it.height) }, width, height) {
                    widgetOverlayLayout(widgets.chosen.map { WidgetFrame(0.0, 0.0, it.width, it.height) }, width, height)
                }
                val scrolls = layout.contentHeight > height + 0.5
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .then(if (scrolls) Modifier.verticalScroll(rememberScrollState()) else Modifier),
                ) {
                    Box(modifier = Modifier.fillMaxWidth().height(layout.contentHeight.dp)) {
                        widgets.chosen.forEachIndexed { index, widget ->
                            val frame = layout.frames[index]
                            WidgetTile(
                                model, serverId, widget, layout.cornerRadius,
                                Modifier.offset(frame.x.dp, frame.y.dp).size(frame.width.dp, frame.height.dp),
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Card(content: @Composable () -> Unit) {
    Surface(shape = RoundedCornerShape(16.dp), tonalElevation = 6.dp, modifier = Modifier.padding(24.dp)) {
        Box(modifier = Modifier.padding(24.dp)) { content() }
    }
}

/** A widget's latest picture, kept while the next one loads (no blank between two pictures). */
@Composable
private fun rememberWidgetPicture(model: ClientViewModel, serverId: String, widget: WidgetSummary): ImageBitmap? {
    var image by remember(serverId, widget.windowId) { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(serverId, widget.windowId, widget.revision) {
        if (widget.revision == 0UL) return@LaunchedEffect
        val next = withContext(Dispatchers.IO) {
            model.widgetPictureOf(serverId, widget.windowId)?.let { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() }
        }
        if (next != null) image = next
    }
    return image
}

@Composable
private fun WidgetTile(model: ClientViewModel, serverId: String, widget: WidgetSummary, cornerRadius: Double, modifier: Modifier) {
    val picture = rememberWidgetPicture(model, serverId, widget)
    val shape = RoundedCornerShape(cornerRadius.dp)
    Box(modifier = modifier.clip(shape), contentAlignment = Alignment.Center) {
        if (picture != null) {
            Image(picture, contentDescription = widget.title, contentScale = ContentScale.FillBounds, modifier = Modifier.fillMaxSize())
        } else {
            Box(modifier = Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surfaceVariant), contentAlignment = Alignment.Center) {
                CircularProgressIndicator(modifier = Modifier.size(24.dp))
            }
        }
    }
}

/**
 * Chooses which of a server's widgets to show and in which order (A-66): the chosen ones first, then the others. A tap adds
 * or removes a widget; the chosen ones move with up and down buttons (the iPad drags them; `docs/ref/ux-parity.md`).
 */
@Composable
fun WidgetPicker(model: ClientViewModel, serverId: String) {
    val widgets = model.widgetSnapshotOf(serverId)?.widgets
    // Its pictures stop in the background too, as the overlay's.
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle, serverId) {
        // Only a start after a stop resumes (agy R23): an observer added to a started lifecycle gets ON_START at once,
        // which would show the widgets a second time.
        var isStopped = false
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_STOP -> { isStopped = true; model.pauseWidgets() }
                Lifecycle.Event.ON_START -> if (isStopped) { isStopped = false; model.resumeWidgets() }
                else -> Unit
            }
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    Dialog(onDismissRequest = { model.finishChoosingWidgets() }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(shape = RoundedCornerShape(16.dp), modifier = Modifier.padding(24.dp).width(520.dp).heightIn(max = 640.dp)) {
            Column(modifier = Modifier.padding(vertical = 16.dp)) {
                Row(modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(stringResource(R.string.widgets_title), style = MaterialTheme.typography.titleLarge)
                    Spacer(modifier = Modifier.weight(1f))
                    TextButton(onClick = { model.finishChoosingWidgets() }) { Text(stringResource(R.string.settings_close)) }
                }
                val all = widgets?.all.orEmpty()
                val chosen = widgets?.chosen.orEmpty()
                val chosenKeys = widgets?.chosenKeys.orEmpty()
                val missing = chosenKeys.filter { key -> all.none { it.key == key } }
                LazyColumn(modifier = Modifier.fillMaxWidth()) {
                    item { SectionTitle(stringResource(R.string.widgets_chosen)) }
                    if (chosen.isEmpty()) item { Hint(stringResource(R.string.widgets_choose_below)) }
                    items(chosen.size, key = { index -> chosen[index].windowId.toLong() }) { index ->
                        val widget = chosen[index]
                        PickerRow(model, serverId, widget, isChosen = true,
                            onToggle = { model.toggleWidgetKey(serverId, widget.key) },
                            onMove = { offset -> model.moveWidgetKey(serverId, widget.key, offset) },
                            canMoveUp = index > 0, canMoveDown = index < chosen.size - 1)
                    }
                    if (widgets?.isListed == true && missing.isNotEmpty()) {
                        item {
                            Row(modifier = Modifier.padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                                Text(stringResource(R.string.widgets_some_missing), style = MaterialTheme.typography.bodySmall,
                                    modifier = Modifier.weight(1f))
                                TextButton(onClick = { model.forgetMissingWidgetKeys(serverId) }) {
                                    Text(stringResource(R.string.widgets_forget_missing))
                                }
                            }
                        }
                    }
                    item { SectionTitle(stringResource(R.string.widgets_other)) }
                    when {
                        widgets == null || !widgets.isListed -> item { Hint(stringResource(R.string.widgets_loading)) }
                        all.isEmpty() -> item { Hint(stringResource(R.string.widgets_server_has_none)) }
                    }
                    items(all.filter { widget -> chosenKeys.none { it == widget.key } }, key = { it.windowId.toLong() }) { widget ->
                        PickerRow(model, serverId, widget, isChosen = false,
                            onToggle = { model.toggleWidgetKey(serverId, widget.key) },
                            onMove = {}, canMoveUp = false, canMoveDown = false)
                    }
                }
            }
        }
    }
}

@Composable
private fun SectionTitle(text: String) {
    Text(text, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(start = 20.dp, end = 20.dp, top = 16.dp, bottom = 4.dp))
}

@Composable
private fun Hint(text: String) {
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 20.dp, vertical = 8.dp))
}

@Composable
private fun PickerRow(
    model: ClientViewModel,
    serverId: String,
    widget: WidgetSummary,
    isChosen: Boolean,
    onToggle: () -> Unit,
    onMove: (Int) -> Unit,
    canMoveUp: Boolean,
    canMoveDown: Boolean,
) {
    Row(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onToggle).padding(horizontal = 20.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        val side = 44.0
        val scale = side / maxOf(1.0, widget.width, widget.height)
        Box(modifier = Modifier.size(side.dp), contentAlignment = Alignment.Center) {
            WidgetTile(model, serverId, widget, WIDGET_CORNER * scale, Modifier.size((widget.width * scale).dp, (widget.height * scale).dp))
        }
        Column(modifier = Modifier.weight(1f)) {
            Text(widget.title, style = MaterialTheme.typography.bodyLarge)
            Text(widget.appName, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (isChosen) {
            IconButton(onClick = { onMove(-1) }, enabled = canMoveUp) {
                Icon(Icons.Filled.KeyboardArrowUp, contentDescription = stringResource(R.string.widgets_move_up))
            }
            IconButton(onClick = { onMove(1) }, enabled = canMoveDown) {
                Icon(Icons.Filled.KeyboardArrowDown, contentDescription = stringResource(R.string.widgets_move_down))
            }
        }
        Icon(
            if (isChosen) Icons.Filled.CheckCircle else Icons.Outlined.Circle,
            contentDescription = null,
            tint = if (isChosen) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/** The server screen's row for the widgets (A-66): what is chosen, and the way to choose. Only for a server that offers them. */
@Composable
fun WidgetSection(model: ClientViewModel, serverId: String) {
    val snapshot = model.widgetSnapshotOf(serverId) ?: return
    if (!snapshot.supportsWidgets) return
    val widgets = snapshot.widgets
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
        modifier = Modifier.fillMaxWidth()) {
        Text(stringResource(R.string.widgets_title), style = MaterialTheme.typography.titleMedium)
        Text(
            when {
                widgets.chosenKeys.isEmpty() -> stringResource(R.string.widgets_none_chosen)
                // A list without any of the chosen widgets is not "not listed" (agy R24).
                widgets.chosen.isEmpty() && widgets.isListed -> stringResource(R.string.widgets_not_on_server)
                widgets.chosen.isEmpty() -> stringResource(R.string.widgets_not_listed)
                else -> widgets.chosen.joinToString(", ") { it.title }
            },
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        TextButton(onClick = { model.chooseWidgets(serverId, showsAfter = false) }) {
            Text(stringResource(R.string.widgets_choose_short))
        }
    }
}
