package com.dmng.deskmelt.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.background
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.dm_android.DiagramLayout
import uniffi.dm_android.IdentifyStep
import uniffi.dm_android.KeyLayout
import uniffi.dm_android.keyboardDiagramKeys
import uniffi.dm_android.keyboardDiagramRowCount
import uniffi.dm_android.keyboardDiagramUnitsWide

/**
 * The keyboard pictures of the settings (graphical settings, 2026-11-29). The table of keys is `dm_client_core::keyboard_diagram`,
 * the one the iPad and the Windows client draw too (`Tests/Fixtures/keyboard-diagram/layouts.json`); here it is a `Canvas`.
 */

/** The alphabet block of a layout, with the keys that set it apart in the accent colour. */
@Composable
fun KeyboardDiagramCanvas(
    layout: DiagramLayout,
    modifier: Modifier = Modifier,
    showsLabels: Boolean = false,
    highlightsDistinguishingKeys: Boolean = true,
) {
    val keys = remember(layout) { keyboardDiagramKeys(layout) }
    val unitsWide = remember { keyboardDiagramUnitsWide() }
    val rows = remember { keyboardDiagramRowCount().toInt() }
    val accent = MaterialTheme.colorScheme.primary
    val ink = MaterialTheme.colorScheme.onSurface
    val measurer = rememberTextMeasurer()
    Canvas(modifier = modifier.aspectRatio((unitsWide / rows).toFloat()).clearAndSetSemantics { }) {
        val unit = (size.width / unitsWide).toFloat()
        val gap = unit * 0.07f
        val corner = CornerRadius(unit * 0.16f)
        for (key in keys) {
            val isHighlighted = highlightsDistinguishingKeys && key.isDistinguishing
            val path = Path()
            for (rect in key.rects) {
                path.addRoundRect(
                    androidx.compose.ui.geometry.RoundRect(
                        left = rect.x.toFloat() * unit + gap, top = rect.y.toFloat() * unit + gap,
                        right = (rect.x + rect.width).toFloat() * unit - gap, bottom = (rect.y + rect.height).toFloat() * unit - gap,
                        cornerRadius = corner,
                    ),
                )
            }
            drawPath(path, if (isHighlighted) accent else ink.copy(alpha = 0.14f))
            drawPath(path, if (isHighlighted) accent else ink.copy(alpha = 0.32f), style = Stroke(width = 0.8f))
            val first = key.rects.firstOrNull()
            if (showsLabels && key.label.isNotEmpty() && first != null) {
                val result = measurer.measure(
                    key.label,
                    TextStyle(fontSize = (unit * 0.42f / density).sp, fontWeight = FontWeight.Medium, color = if (isHighlighted) Color.White else ink.copy(alpha = 0.8f)),
                )
                drawText(
                    result,
                    topLeft = Offset(
                        (first.x + first.width / 2).toFloat() * unit - result.size.width / 2f,
                        (first.y + first.height / 2).toFloat() * unit - result.size.height / 2f,
                    ),
                )
            }
        }
    }
}

/** The layout the setting draws; Automatic has no picture of its own. */
fun KeyLayout.diagramLayout(): DiagramLayout? = when (this) {
    KeyLayout.AUTOMATIC -> null
    KeyLayout.JIS -> DiagramLayout.JIS
    KeyLayout.ANSI -> DiagramLayout.ANSI
    KeyLayout.ISO -> DiagramLayout.ISO
}

/** The string of a layout's name (`layout_jis` …). */
fun layoutNameResource(layout: KeyLayout): Int = when (layout) {
    KeyLayout.AUTOMATIC -> R.string.layout_automatic
    KeyLayout.JIS -> R.string.layout_jis
    KeyLayout.ANSI -> R.string.layout_ansi
    KeyLayout.ISO -> R.string.layout_iso
}

/** The layout of an `LMGetKbdType()` value the identification found (40 ANSI, 41 ISO, 42 JIS). */
fun diagramLayoutOfKeyboardType(keyboardType: UInt): DiagramLayout? = when (keyboardType) {
    40u -> DiagramLayout.ANSI
    41u -> DiagramLayout.ISO
    42u -> DiagramLayout.JIS
    else -> null
}

/**
 * "Keyboard Layout" as thumbnails with the names below, as System Settings offers the appearance: the selected one has a frame and a
 * bold name. Replaces the menu of the same four choices.
 */
@Composable
fun KeyboardLayoutChoices(selected: KeyLayout, onSelect: (KeyLayout) -> Unit, modifier: Modifier = Modifier) {
    Row(modifier = modifier.fillMaxWidth().testTag("KeyboardLayoutChoices"), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        for (choice in listOf(KeyLayout.AUTOMATIC, KeyLayout.JIS, KeyLayout.ANSI, KeyLayout.ISO)) {
            val isSelected = choice == selected
            val name = stringResource(layoutNameResource(choice))
            val frame = if (isSelected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.15f)
            Column(
                modifier = Modifier
                    .weight(1f)
                    .clickable(role = Role.RadioButton) { onSelect(choice) }
                    .semantics { this.selected = isSelected; contentDescription = name }
                    .testTag("KeyboardLayout-${choice.name.lowercase()}"),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.05f))
                        .border(if (isSelected) 3.dp else 1.dp, frame, RoundedCornerShape(8.dp))
                        .padding(6.dp),
                ) {
                    val drawn = choice.diagramLayout()
                    if (drawn != null) {
                        KeyboardDiagramCanvas(drawn, modifier = Modifier.fillMaxWidth())
                    } else {
                        // Automatic: the layout of the keyboard that is attached, shown as two layouts cut in half.
                        Box(modifier = Modifier.fillMaxWidth()) {
                            Box(modifier = Modifier.fillMaxWidth().clip(HalfShape(isLeading = true))) {
                                KeyboardDiagramCanvas(DiagramLayout.ANSI, modifier = Modifier.fillMaxWidth(), highlightsDistinguishingKeys = false)
                            }
                            Box(modifier = Modifier.fillMaxWidth().clip(HalfShape(isLeading = false))) {
                                KeyboardDiagramCanvas(DiagramLayout.JIS, modifier = Modifier.fillMaxWidth(), highlightsDistinguishingKeys = false)
                            }
                        }
                    }
                }
                Text(
                    name,
                    style = MaterialTheme.typography.bodySmall,
                    fontWeight = if (isSelected) FontWeight.Bold else FontWeight.Normal,
                    color = if (isSelected) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
            }
        }
    }
}

/** Half of the picture: the left or the right one (the "Auto" thumbnail of System Settings cuts it in two the same way). */
private class HalfShape(private val isLeading: Boolean) : androidx.compose.ui.graphics.Shape {
    override fun createOutline(size: Size, layoutDirection: androidx.compose.ui.unit.LayoutDirection, density: androidx.compose.ui.unit.Density) =
        androidx.compose.ui.graphics.Outline.Rectangle(
            androidx.compose.ui.geometry.Rect(
                left = if (isLeading) 0f else size.width / 2f, top = 0f,
                right = if (isLeading) size.width / 2f else size.width, bottom = size.height,
            ),
        )
}

/** A key cap: a rounded rectangle with the key's name. */
@Composable
private fun KeyCapBox(title: String, width: androidx.compose.ui.unit.Dp, isHighlighted: Boolean = false, fontSize: Int = 14) {
    val ink = MaterialTheme.colorScheme.onSurface
    val shape = RoundedCornerShape(7.dp)
    Box(
        modifier = Modifier
            .width(width)
            .height(34.dp)
            .clip(shape)
            .background(if (isHighlighted) MaterialTheme.colorScheme.primary else ink.copy(alpha = 0.12f))
            .border(0.7.dp, ink.copy(alpha = 0.3f), shape),
        contentAlignment = Alignment.Center,
    ) {
        Text(title, fontSize = fontSize.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, color = if (isHighlighted) Color.White else ink)
    }
}

/** The picture of "Identify Keyboard": the Shift key and the key beside it that is asked for, and the layout once it is found. */
@Composable
fun KeyboardIdentificationFigure(step: IdentifyStep, modifier: Modifier = Modifier) {
    val ink = MaterialTheme.colorScheme.onSurface
    val accent = MaterialTheme.colorScheme.primary
    val shift: @Composable () -> Unit = {
        Box(
            modifier = Modifier
                .width(120.dp).height(44.dp)
                .clip(RoundedCornerShape(8.dp))
                .background(ink.copy(alpha = 0.12f))
                .border(0.7.dp, ink.copy(alpha = 0.3f), RoundedCornerShape(8.dp)),
            contentAlignment = Alignment.Center,
        ) { Text("⇧", fontSize = 22.sp, fontWeight = FontWeight.SemiBold, color = ink) }
    }
    val asked: @Composable () -> Unit = {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text("↓", fontSize = 30.sp, fontWeight = FontWeight.Bold, color = accent)
            Box(
                modifier = Modifier.width(44.dp).height(44.dp).clip(RoundedCornerShape(8.dp)).background(accent),
                contentAlignment = Alignment.Center,
            ) { Text("?", fontSize = 18.sp, fontWeight = FontWeight.SemiBold, color = Color.White) }
        }
    }
    Box(modifier = modifier.fillMaxWidth().padding(vertical = 8.dp).clearAndSetSemantics { }.testTag("KeyboardIdentificationFigure"), contentAlignment = Alignment.Center) {
        when (step) {
            is IdentifyStep.RightOfLeftShift -> Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Bottom) { shift(); asked() }
            is IdentifyStep.LeftOfRightShift -> Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Bottom) { asked(); shift() }
            is IdentifyStep.Finished -> {
                val layout = diagramLayoutOfKeyboardType(step.keyboardType)
                if (layout != null) KeyboardDiagramCanvas(layout, modifier = Modifier.fillMaxWidth(), showsLabels = true)
            }
        }
    }
}

/** "Right ⌘ Is the Windows Key": the two ⌘ keys and what each sends to a Windows server whose ⌘ is Ctrl. */
@Composable
fun CommandKeysFigure(isRightCommandWindowsKey: Boolean, modifier: Modifier = Modifier) {
    val ink = MaterialTheme.colorScheme.onSurface
    val description = stringResource(if (isRightCommandWindowsKey) R.string.command_keys_left_ctrl_right_windows else R.string.command_keys_both_ctrl)
    val column: @Composable (String, Boolean) -> Unit = { sends, isHighlighted ->
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            KeyCapBox("⌘", 52.dp)
            Text("↓", fontSize = 16.sp, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.onSurfaceVariant)
            KeyCapBox(sends, 52.dp, isHighlighted, fontSize = if (sends == "⊞") 20 else 14)
        }
    }
    Box(
        modifier = modifier.fillMaxWidth().padding(vertical = 8.dp).semantics { contentDescription = description }.testTag("CommandKeysFigure"),
        contentAlignment = Alignment.Center,
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Top) {
            column("Ctrl", false)
            // The space bar between the keys says which is the left one and which the right one.
            Box(
                modifier = Modifier
                    .width(130.dp).height(34.dp)
                    .clip(RoundedCornerShape(7.dp))
                    .background(ink.copy(alpha = 0.08f))
                    .border(0.7.dp, ink.copy(alpha = 0.2f), RoundedCornerShape(7.dp)),
            )
            column(if (isRightCommandWindowsKey) "⊞" else "Ctrl", isRightCommandWindowsKey)
        }
    }
}

/** A key cap as wide as its name needs (at least a key's width): the keys of a rule in the key mapping screen. */
@Composable
fun KeyCapChip(title: String, isHighlighted: Boolean = false, isCompact: Boolean = false) {
    val ink = MaterialTheme.colorScheme.onSurface
    val shape = RoundedCornerShape(if (isCompact) 5.dp else 7.dp)
    Box(
        modifier = Modifier
            .defaultMinSize(minWidth = if (isCompact) 22.dp else 34.dp, minHeight = if (isCompact) 22.dp else 34.dp)
            .clip(shape)
            .background(if (isHighlighted) MaterialTheme.colorScheme.primary else ink.copy(alpha = 0.12f))
            .border(0.7.dp, ink.copy(alpha = 0.3f), shape)
            .padding(horizontal = if (isCompact) 5.dp else 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(title, fontSize = if (isCompact) 11.sp else 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, color = if (isHighlighted) Color.White else ink)
    }
}

/** The modifier symbols at the start of a chord's name (`⌃⌥C`: ⌃ and ⌥) and the name of its key (`C`). */
fun chordParts(chordName: String): Pair<List<String>, String> {
    val modifiers = chordName.takeWhile { it in "⌃⌥⇧⌘" }
    return modifiers.map { it.toString() } to chordName.removePrefix(modifiers)
}

/** What a key mapping rule says, as key caps: the key, an arrow, then the modifiers and the key it sends. */
@Composable
fun KeyRuleCaps(fromName: String, toName: String, modifier: Modifier = Modifier) {
    val (modifiers, key) = chordParts(toName)
    Row(
        modifier = modifier.semantics { contentDescription = "$fromName → $toName" },
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        KeyCapChip(fromName)
        Text("→", color = MaterialTheme.colorScheme.onSurfaceVariant)
        modifiers.forEach { KeyCapChip(it) }
        KeyCapChip(key, isHighlighted = true)
    }
}
