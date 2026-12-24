package com.dmng.deskmelt.android

import androidx.annotation.StringRes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.DesktopMac
import androidx.compose.material.icons.filled.Devices
import androidx.compose.material.icons.filled.GridView
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import uniffi.dm_android.ConnectionState
import uniffi.dm_android.ServerKind

/**
 * The primary button (`BrandButtonStyle`): white semibold text on the brand gradient, a corner radius of 8, lighter while
 * pressed and faded when disabled. At least 44 dp high, which a finger needs.
 */
@Composable
fun BrandButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    content: @Composable RowScope.() -> Unit,
) {
    val interaction = remember { MutableInteractionSource() }
    val isPressed by interaction.collectIsPressedAsState()
    Row(
        modifier = modifier
            .heightIn(min = 44.dp)
            .alpha(if (!enabled) 0.45f else if (isPressed) 0.88f else 1f)
            .clip(BrandShapes.Medium)
            .background(MaterialTheme.brand.gradient)
            .clickable(interactionSource = interaction, indication = null, enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ProvideTextStyle(MaterialTheme.typography.labelLarge.copy(color = Color.White, fontWeight = FontWeight.SemiBold)) {
            content()
        }
    }
}

/**
 * A card (`cardStyle`): padded, a corner radius of 16 and a hairline border; with [accent], a 3 dp strip of that color along
 * the top (the lock banner's warning).
 */
@Composable
fun DeskMeltCard(
    modifier: Modifier = Modifier,
    accent: Color? = null,
    borderColor: Color = MaterialTheme.brand.cardBorder,
    borderWidth: Dp = 1.dp,
    contentPadding: Dp = 16.dp,
    onClick: (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val body: @Composable () -> Unit = {
        Column {
            if (accent != null) Box(Modifier.fillMaxWidth().height(3.dp).background(accent))
            Column(modifier = Modifier.padding(contentPadding), content = content)
        }
    }
    if (onClick != null) {
        Surface(
            onClick = onClick,
            modifier = modifier,
            shape = BrandShapes.Card,
            color = MaterialTheme.colorScheme.surface,
            border = BorderStroke(borderWidth, borderColor),
            shadowElevation = 1.dp,
            content = body,
        )
    } else {
        Surface(
            modifier = modifier,
            shape = BrandShapes.Card,
            color = MaterialTheme.colorScheme.surface,
            border = BorderStroke(borderWidth, borderColor),
            shadowElevation = 1.dp,
            content = body,
        )
    }
}

/** The name of the remote machine's kind as the menus say it ("Mac" or "Windows"): the platform of a snapshot. */
@StringRes
fun platformNameRes(platform: ServerKind?): Int = if (platform == ServerKind.WINDOWS) R.string.platform_windows else R.string.platform_mac

/**
 * The icon of a server (`ServerIcon`): a rounded square (corner = size × 0.2237, the shape of an app icon) in the brand
 * gradient with a white symbol for the kind of machine ([platform]).
 */
@Composable
fun ServerIcon(platform: ServerKind, size: Dp, modifier: Modifier = Modifier) {
    Box(
        modifier = modifier
            .size(size)
            .clip(RoundedCornerShape(size * 0.2237f))
            .background(MaterialTheme.brand.gradient),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = when (platform) {
                ServerKind.MAC -> Icons.Filled.DesktopMac
                ServerKind.WINDOWS -> Icons.Filled.GridView
                ServerKind.UNKNOWN -> Icons.Filled.Devices
            },
            contentDescription = null,
            tint = Color.White,
            modifier = Modifier.size(size * 0.5f),
        )
    }
}

/**
 * The app's own icon, as the launcher shows it without the system's mask: the adaptive icon's white background and its
 * foreground (the artwork at 55 % of a 108 dp canvas, so 1.36 × brings it to the Apple icon's 75 %) in a rounded square.
 */
@Composable
fun AppIcon(size: Dp, modifier: Modifier = Modifier) {
    Box(
        modifier = modifier
            .size(size)
            .clip(RoundedCornerShape(size * 0.2237f))
            .background(Color.White)
            .border(BorderStroke(1.dp, MaterialTheme.brand.cardBorder), RoundedCornerShape(size * 0.2237f)),
        contentAlignment = Alignment.Center,
    ) {
        Image(
            painter = painterResource(R.drawable.ic_launcher_foreground),
            contentDescription = null,
            modifier = Modifier.requiredSize(size * 1.36f),
        )
    }
}

/** The color of a connection's dot: green connected, orange connecting or reconnecting, red failed, gray closed. */
@Composable
fun connectionColor(state: ConnectionState?): Color = when (state) {
    is ConnectionState.Connected -> MaterialTheme.brand.success
    is ConnectionState.Connecting, is ConnectionState.Reconnecting -> MaterialTheme.brand.warning
    is ConnectionState.Failed -> MaterialTheme.brand.danger
    is ConnectionState.Closed, null -> MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.4f)
}

/** A small dot (`StatusDot`): 8 dp with a hairline edge. */
@Composable
fun ConnectionDot(color: Color, modifier: Modifier = Modifier, size: Dp = 8.dp) {
    Box(modifier = modifier.size(size).clip(CircleShape).background(color))
}

/** The padlock that stands for a locked server where its state is a dot (the sidebar's row, the state pill). */
@Composable
fun LockMark(modifier: Modifier = Modifier) {
    Icon(Icons.Filled.Lock, contentDescription = null, tint = MaterialTheme.brand.warning, modifier = modifier.size(12.dp))
}

/** The short word of a connection (`StatePill`'s text). */
@Composable
fun connectionWord(state: ConnectionState?, isLocked: Boolean = false): String = when {
    state is ConnectionState.Connected && isLocked -> stringResource(R.string.pill_locked)
    state is ConnectionState.Connected -> stringResource(R.string.pill_connected)
    state is ConnectionState.Connecting -> stringResource(R.string.pill_connecting)
    state is ConnectionState.Reconnecting -> stringResource(R.string.pill_reconnecting)
    state is ConnectionState.Failed -> stringResource(R.string.pill_failed)
    else -> stringResource(R.string.pill_not_connected)
}

/** The state of a server as a capsule (`StatePill`): a dot and a word on the light brand color. */
@Composable
fun StatePill(state: ConnectionState?, isLocked: Boolean = false, modifier: Modifier = Modifier) {
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(50))
            .background(MaterialTheme.brand.brandLight)
            .padding(horizontal = 8.dp, vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        // A padlock instead of the dot while the screen of the server is locked.
        if (isLocked) LockMark() else ConnectionDot(connectionColor(state))
        Text(
            connectionWord(state, isLocked),
            style = MaterialTheme.typography.labelMedium,
            fontWeight = FontWeight.Medium,
            color = MaterialTheme.colorScheme.onSurface,
        )
    }
}
