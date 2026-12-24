package com.dmng.deskmelt.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.luminance
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.dm_android.ThumbnailShape
import uniffi.dm_android.gamepadLocatorControlAt
import uniffi.dm_android.gamepadLocatorShapes
import uniffi.dm_android.settingsThumbnailHeight
import uniffi.dm_android.settingsThumbnailRoleRgb
import uniffi.dm_android.settingsThumbnailShapes
import uniffi.dm_android.settingsThumbnailWidth

/**
 * A choice that is a picture (graphical settings, 2026-11-29): the small pictures of `dm_client_core::settings_thumbnail`, the
 * table Swift writes and every client draws, shown as cards with the name below as the Appearance setting of System Settings does.
 */

/** One picture by its name (`windowSizeFit` …), drawn with the colours of the roles. */
@Composable
fun SettingsThumbnailCanvas(name: String, modifier: Modifier = Modifier) {
    val shapes = remember(name) { settingsThumbnailShapes(name) }
    ThumbnailShapesCanvas(shapes, modifier)
}

/** A small game controller with the control [controlId] lit (`GamepadControlInfo.id`): where the control is, for a profile's rows. */
@Composable
fun GamepadLocatorCanvas(controlId: String, modifier: Modifier = Modifier) {
    val shapes = remember(controlId) { gamepadLocatorShapes(controlId) }
    ThumbnailShapesCanvas(shapes, modifier)
}

/** Shapes on the 160 × 100 grid of the settings' pictures, in the colours of their roles (light and dark). */
@Composable
fun ThumbnailShapesCanvas(shapes: List<ThumbnailShape>, modifier: Modifier = Modifier) {
    val gridWidth = remember { settingsThumbnailWidth() }
    val gridHeight = remember { settingsThumbnailHeight() }
    val isDark = MaterialTheme.colorScheme.background.luminance() < 0.5f
    val accent = MaterialTheme.colorScheme.primary
    Canvas(modifier = modifier.aspectRatio((gridWidth / gridHeight).toFloat())) {
        val scale = (size.width / gridWidth).toFloat()
        for (shape in shapes) {
            val topLeft = Offset(shape.x.toFloat() * scale, shape.y.toFloat() * scale)
            val shapeSize = Size(shape.width.toFloat() * scale, shape.height.toFloat() * scale)
            val radius = CornerRadius(shape.cornerRadius.toFloat() * scale)
            shape.fill?.let { role ->
                val color = roleColor(role, isDark, accent)
                if (shape.kind == "ellipse") drawOval(color, topLeft, shapeSize) else drawRoundRect(color, topLeft, shapeSize, radius)
            }
            shape.stroke?.let { role ->
                val color = roleColor(role, isDark, accent)
                val style = Stroke(
                    width = (shape.strokeWidth.toFloat() * scale).coerceAtLeast(1f),
                    pathEffect = if (shape.isDashed) PathEffect.dashPathEffect(floatArrayOf(3f * scale, 2f * scale)) else null,
                )
                if (shape.kind == "ellipse") drawOval(color, topLeft, shapeSize, style = style) else drawRoundRect(color, topLeft, shapeSize, radius, style)
            }
        }
    }
}

/** The colour of a role: the table Swift writes (through Rust), the theme's primary colour for `accent`. */
private fun roleColor(role: String, isDark: Boolean, accent: Color): Color {
    if (role == "accent") return accent
    return roleColors.getOrPut(role to isDark) {
        settingsThumbnailRoleRgb(role, isDark)?.let { Color(0xFF000000L or it.toLong()) } ?: Color.Gray
    }
}

private val roleColors = HashMap<Pair<String, Boolean>, Color>()

/** One choice of a [ThumbnailChoices]: the value, its name below the picture and the picture's name. */
data class ThumbnailOption<T>(val value: T, val title: String, val thumbnail: String)

/**
 * A setting whose choices are pictures: the title above, the cards in rows of [columns] (all in one row by default) and the
 * selected card framed with its name in bold. Each card's test tag is `<tagPrefix>-<index>`.
 */
@Composable
fun <T> ThumbnailChoices(
    title: String,
    options: List<ThumbnailOption<T>>,
    selected: T,
    onSelect: (T) -> Unit,
    tagPrefix: String,
    modifier: Modifier = Modifier,
    // At least three columns: two cards are as wide as the cards of a row of three (the free column stays empty).
    columns: Int = maxOf(3, options.size),
) {
    Column(modifier = modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(title, style = MaterialTheme.typography.bodyLarge)
        options.chunked(columns.coerceAtLeast(1)).forEachIndexed { rowIndex, row ->
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                row.forEachIndexed { columnIndex, option ->
                    val isSelected = option.value == selected
                    val frame = if (isSelected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.15f)
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .clickable(role = androidx.compose.ui.semantics.Role.RadioButton) { onSelect(option.value) }
                            .semantics { this.selected = isSelected; contentDescription = option.title }
                            .testTag("$tagPrefix-${rowIndex * columns.coerceAtLeast(1) + columnIndex}"),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        SettingsThumbnailCanvas(
                            option.thumbnail,
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(8.dp))
                                .background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.05f))
                                .border(if (isSelected) 3.dp else 1.dp, frame, RoundedCornerShape(8.dp))
                                .padding(6.dp),
                        )
                        Text(
                            option.title,
                            style = MaterialTheme.typography.bodySmall,
                            fontWeight = if (isSelected) FontWeight.Bold else FontWeight.Normal,
                            color = if (isSelected) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                            textAlign = TextAlign.Center,
                        )
                    }
                }
                repeat((columns - row.size).coerceAtLeast(0)) { Spacer(modifier = Modifier.weight(1f)) }
            }
        }
    }
}

/** A picture of what a setting does in a row of its own, centred under the control; dimmed when the setting is off. */
@Composable
fun SettingsPictureRow(name: String, isDimmed: Boolean = false, modifier: Modifier = Modifier) {
    androidx.compose.foundation.layout.Box(
        modifier = modifier.fillMaxWidth().padding(vertical = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        SettingsThumbnailCanvas(
            name,
            modifier = Modifier.width(120.dp).alpha(if (isDimmed) 0.45f else 1f),
        )
    }
}

/** How long the control that was tapped stays lit before the key choice opens, so that the tap is seen (the iPad shows it lit while its sheet is up). */
private const val PICK_FEEDBACK_MILLIS = 160L

/**
 * A game controller to tap: the control nearest to the touch is picked (`gamepad_locator_control_at`, which lets a finger hit the
 * small stick directions), lit in the accent colour for a moment, and then [onPick] is told its id (`GamepadControlInfo.id`).
 * The control [litId] is lit too (for a caller that keeps one lit).
 */
@Composable
fun GamepadPickerCanvas(litId: String?, onPick: (String) -> Unit, modifier: Modifier = Modifier) {
    var tapped by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val lit = tapped ?: litId
    val shapes = remember(lit) { gamepadLocatorShapes(lit ?: "none") }
    val gridWidth = remember { settingsThumbnailWidth() }
    ThumbnailShapesCanvas(
        shapes,
        modifier = modifier.pointerInput(Unit) {
            detectTapGestures { offset ->
                // A second tap while the first one is shown is ignored.
                if (tapped != null) return@detectTapGestures
                val scale = (size.width / gridWidth).toFloat()
                gamepadLocatorControlAt((offset.x / scale).toDouble(), (offset.y / scale).toDouble())?.let { controlId ->
                    tapped = controlId
                    scope.launch {
                        delay(PICK_FEEDBACK_MILLIS)
                        onPick(controlId)
                        tapped = null
                    }
                }
            }
        },
    )
}
