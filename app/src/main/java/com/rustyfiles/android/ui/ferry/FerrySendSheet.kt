package com.rustyfiles.android.ui.ferry

import com.rustyfiles.android.SHARE_NAME
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Language
import androidx.compose.material.icons.rounded.Save
import androidx.compose.material.icons.automirrored.rounded.Send
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.rustyfiles.android.data.FileRepository
import com.rustyfiles.android.data.Format
import com.rustyfiles.android.data.Operations
import com.rustyfiles.android.data.Prefs
import com.rustyfiles.android.ferry.FerryManager
import com.rustyfiles.android.ui.browse.PageSheet
import com.rustyfiles.android.ui.components.AlertButton
import com.rustyfiles.android.ui.components.Cell
import com.rustyfiles.android.ui.components.IosAlert
import com.rustyfiles.android.ui.components.Section
import com.rustyfiles.android.ui.components.SettingsIcon
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

/**
 * The share sheet of Ferry: the devices around as bubbles, tap one to send (AirDrop's row). `external`: the files came from
 * another app (shared into rustyfiles), so they can also be saved into the phone.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun FerrySendSheet(paths: List<String>, external: Boolean, onBrowser: () -> Unit = {}, onDismiss: () -> Unit) {
    val c = Ios.colors
    val s by FerryManager.state.collectAsState()
    val settings by Prefs.settings.collectAsState()
    var total by remember { mutableStateOf<Long?>(null) }
    val sentTo = remember { mutableStateListOf<String>() }
    var address by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(paths) { total = withContext(Dispatchers.IO) { FileRepository.measure(paths.map { File(it) }).first } }
    LaunchedEffect(Unit) { if (!s.running) FerryManager.start() }
    val title = if (paths.size == 1) File(paths[0]).name else "${paths.size} items"
    PageSheet("Send with $SHARE_NAME", onDismiss) {
        Text(
            "$title${total?.let { " · ${Format.size(it)}" } ?: ""}",
            style = IosType.subhead, color = c.secondaryLabel, textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 4.dp),
        )
        Section(header = "Nearby") {
            if (s.peers.isEmpty()) {
                Box(Modifier.fillMaxWidth().height(180.dp), contentAlignment = Alignment.Center) {
                    Radar(active = s.running && s.ready, modifier = Modifier.fillMaxWidth()) {
                        Text(if (!settings.ferryEnabled) "$SHARE_NAME is off" else "Looking…", style = IosType.footnote, color = c.secondaryLabel)
                    }
                }
            } else {
                FlowRow(Modifier.fillMaxWidth().padding(8.dp), horizontalArrangement = Arrangement.SpaceEvenly) {
                    for (p in s.peers) {
                        val t = s.transfers.firstOrNull { it.outgoing && it.peerName == p.name && it.title.isNotEmpty() && p.id in sentTo }
                        val status = when {
                            t == null -> null
                            !t.finished -> if (t.done == 0L) "Waiting…" else "Sending…"
                            t.ok -> "Sent"
                            t.cancelled -> "Cancelled"
                            else -> "Failed"
                        }
                        PeerBubble(p, status, t?.takeIf { !it.finished }?.fraction) {
                            if (p.id !in sentTo) {
                                sentTo.add(p.id)
                                FerryManager.send(p, paths)
                            }
                        }
                    }
                }
            }
        }
        Section(footer = "No rustyfiles on the Mac or PC? Share with a browser: it opens an address from this phone, nothing to install.") {
            Cell("Share with a Browser (Mac, PC…)", icon = { SettingsIcon(Icons.Rounded.Language, c.blue) }, titleColor = c.tint, onClick = onBrowser)
            Cell("Send to Address…", icon = { SettingsIcon(Icons.AutoMirrored.Rounded.Send, c.green) }, titleColor = c.tint, divider = external, onClick = { address = "" })
            if (external) Cell("Save to Downloads", icon = { SettingsIcon(Icons.Rounded.Save, c.blue) }, titleColor = c.tint, divider = false, onClick = {
                @Suppress("DEPRECATION")
                val dl = android.os.Environment.getExternalStoragePublicDirectory(android.os.Environment.DIRECTORY_DOWNLOADS)
                Operations.copy(paths.map { File(it) }, dl, move = true)
                onDismiss()
            })
        }
        Spacer(Modifier.height(24.dp))
    }
    address?.let { a ->
        IosAlert(
            "Send to Address", "host:port of the other device (its $SHARE_NAME or Ferry port).",
            field = a, onFieldChange = { address = it }, fieldPlaceholder = "192.168.1.20:52000",
            buttons = listOf(AlertButton("Cancel") {}, AlertButton("Send", bold = true) { FerryManager.sendToAddress(a, paths) }),
            onDismiss = { address = null },
        )
    }
}

/** A pairing's code, to compare on both screens (rustyfiles asks the same on the other device). */
@Composable
fun PairingPrompt() {
    val s by FerryManager.state.collectAsState()
    val p = s.pairing ?: return
    IosAlert(
        title = "Pair with “${p.peerName}”?",
        message = "Check that the other device shows the same code:\n\n${p.code.chunked(3).joinToString(" ")}\n\nPaired devices can send to each other without being visible to everyone.",
        buttons = listOf(AlertButton("Cancel") { FerryManager.confirmPairing(false) }, AlertButton("Pair", bold = true) { FerryManager.confirmPairing(true) }),
        onDismiss = { },
    )
}
