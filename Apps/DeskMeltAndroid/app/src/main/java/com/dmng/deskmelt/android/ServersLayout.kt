package com.dmng.deskmelt.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Devices
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import uniffi.dm_android.SavedServerEntry

/** The width, in dp, from which the server list and the server's screen sit side by side. */
private const val TWO_PANE_MINIMUM_DP = 600

/**
 * The server list and the screen of the server being viewed (A-16), laid out like the iPad's `MainView`: on a tablet (the
 * shortest side of the screen at least 600 dp) that is at least 600 dp wide the list is a sidebar with the server being
 * viewed outlined, and the server's screen fills the rest; selecting a server connects to it, as on the iPad; nothing is selected
 * when the app comes up. Anywhere else (a phone, a handheld in landscape,
 * like an iPhone) the list and the server's screen are two screens in turn.
 */
@Composable
fun ServersHome(model: ClientViewModel, onAdd: () -> Unit, onConnect: (SavedServerEntry) -> Unit) {
    val isTablet = LocalConfiguration.current.smallestScreenWidthDp >= TWO_PANE_MINIMUM_DP
    BoxWithConstraints(modifier = Modifier.fillMaxSize()) {
        if (!(isTablet && maxWidth >= TWO_PANE_MINIMUM_DP.dp)) {
            if (model.screen == AppScreen.Server) ServerScreen(model, onConnect = onConnect) else ServersScreen(model, onAdd, onConnect)
            return@BoxWithConstraints
        }
        Row(modifier = Modifier.fillMaxSize()) {
            Box(modifier = Modifier.width(280.dp).fillMaxHeight()) {
                ServersScreen(model, onAdd, onConnect, isSidebar = true)
            }
            VerticalDivider(color = MaterialTheme.brand.cardBorder)
            Box(modifier = Modifier.weight(1f).fillMaxHeight()) {
                val viewed = model.viewedServerId
                // A server that was disconnected is still shown, with the button that connects it again.
                if (viewed != null && (model.connections.containsKey(viewed) || model.savedServers.any { it.id == viewed })) {
                    ServerScreen(model, isInTwoPane = true, onConnect = onConnect)
                } else {
                    NoServerSelected(model, onAdd)
                }
            }
        }
    }
}

/** The detail with no server in it (`emptyState` of the iPad's `MainView`): a bar with the buttons, and the way to add one. */
@Composable
private fun NoServerSelected(model: ClientViewModel, onAdd: () -> Unit) {
    Column(modifier = Modifier.fillMaxSize()) {
        ScreenTopBar(title = "", onBack = null) { StageAndSettingsButtons(model) }
        ContentUnavailable(
            icon = Icons.Filled.Devices,
            title = stringResource(R.string.no_server_selected),
            description = stringResource(R.string.no_server_hint_sidebar),
            modifier = Modifier.weight(1f).padding(top = 48.dp),
        ) {
            BrandButton(onClick = onAdd) { Text(stringResource(R.string.add_server)) }
        }
    }
}
