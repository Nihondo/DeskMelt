package com.dmng.deskmelt.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.semantics.clearAndSetSemantics
import uniffi.dm_android.longPressRingProgress

/**
 * The animated ring for a long press time in seconds: it fills over `duration`, stays full for a moment and starts again
 * (`long_press_ring_progress` in Rust, the iPad's `LongPressRingPreview`, P-long-press-ring-preview).
 */
@Composable
fun LongPressRingView(duration: Double, modifier: Modifier = Modifier) {
    var progress by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(duration) {
        val start = withFrameNanos { it }
        while (true) {
            val now = withFrameNanos { it }
            progress = longPressRingProgress((now - start) / 1_000_000_000.0, duration).toFloat()
        }
    }
    val track = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.18f)
    val ring = MaterialTheme.colorScheme.primary
    Canvas(modifier = modifier.size(26.dp).clearAndSetSemantics { }) {
        val stroke = 3.dp.toPx()
        val inset = stroke / 2
        val arcSize = Size(size.width - stroke, size.height - stroke)
        drawArc(track, 0f, 360f, useCenter = false, topLeft = Offset(inset, inset), size = arcSize, style = Stroke(stroke))
        drawArc(ring, -90f, 360f * progress, useCenter = false, topLeft = Offset(inset, inset), size = arcSize, style = Stroke(stroke, cap = StrokeCap.Round))
    }
}
