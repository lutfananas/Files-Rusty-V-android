package com.rustyfiles.android.ui.ferry

import com.rustyfiles.android.SHARE_NAME
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Language
import androidx.compose.material.icons.rounded.Link
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.automirrored.rounded.Send
import androidx.compose.material.icons.rounded.Speed
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material.icons.rounded.WifiOff
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.rustyfiles.android.data.Format
import com.rustyfiles.android.data.Prefs
import com.rustyfiles.android.ferry.FerryManager
import com.rustyfiles.android.ferry.Peer
import com.rustyfiles.android.ui.LocalAppActions
import com.rustyfiles.android.ui.components.ActionSheet
import com.rustyfiles.android.ui.components.AlertButton
import com.rustyfiles.android.ui.components.BarIcon
import com.rustyfiles.android.ui.components.Cell
import com.rustyfiles.android.ui.components.IosAlert
import com.rustyfiles.android.ui.components.LargeTitle
import com.rustyfiles.android.ui.components.NavBar
import com.rustyfiles.android.ui.components.PillButton
import com.rustyfiles.android.ui.components.Section
import com.rustyfiles.android.ui.components.Segmented
import com.rustyfiles.android.ui.components.SettingsIcon
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType
import kotlinx.coroutines.launch

fun speedLine(p: Peer): String? = when {
    p.estimateBps > 0 && p.estimateSource == "measured" -> "~${Format.speed(p.estimateBps)}"
    p.estimateBps > 0 && p.estimateSource == "transfer" -> "~${Format.speed(p.estimateBps)}"
    p.estimateBps > 0 -> "≈ ${Format.speed(p.estimateBps)}"
    p.rttMs > 0 -> "${p.rttMs} ms"
    else -> null
}

/**
 * Ferry, rustyfiles' AirDrop: this phone on the radar, who may send to it, the devices around, the transfers, and the paired devices.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun FerryScreen(bottomPadding: Dp, onRequestPermission: () -> Unit) {
    val ctx = LocalContext.current
    val actions = LocalAppActions.current
    val c = Ios.colors
    val s by FerryManager.state.collectAsState()
    val settings by Prefs.settings.collectAsState()
    val scope = rememberCoroutineScope()
    val list = rememberLazyListState()
    val collapsed by remember { derivedStateOf { list.firstVisibleItemIndex > 0 || list.firstVisibleItemScrollOffset > 90 } }
    var peerMenu by remember { mutableStateOf<Peer?>(null) }
    var sendTo by remember { mutableStateOf<Peer?>(null) }
    var address by remember { mutableStateOf<String?>(null) }
    var pairAddress by remember { mutableStateOf<String?>(null) }
    var forget by remember { mutableStateOf<Peer?>(null) }
    val pickForBrowser = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris: List<Uri> ->
        if (uris.isNotEmpty()) scope.launch { actions.shareWithBrowser(FerryManager.stage(ctx, uris)) }
    }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris: List<Uri> ->
        val peer = sendTo
        val addr = pickAddress
        sendTo = null
        pickAddress = null
        if (uris.isNotEmpty()) scope.launch {
            val paths = FerryManager.stage(ctx, uris)
            if (addr != null) FerryManager.sendToAddress(addr, paths) else if (peer != null) FerryManager.send(peer, paths)
        }
    }
    val needPermission = FerryManager.needsLocalNetworkPermission(ctx)

    // visible to everyone while this screen is on screen, like the Mac's Settings › Ferry page
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle) {
        var shown = false
        fun show(on: Boolean) {
            if (on != shown) { shown = on; FerryManager.screenShowing(on) }
        }
        val observer = LifecycleEventObserver { _, e ->
            if (e == Lifecycle.Event.ON_START) show(true) else if (e == Lifecycle.Event.ON_STOP) show(false)
        }
        lifecycle.addObserver(observer)
        show(lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED))
        onDispose {
            lifecycle.removeObserver(observer)
            show(false)
        }
    }

    Column(Modifier.fillMaxSize().background(c.background)) {
        NavBar(SHARE_NAME, collapsed, trailing = { BarIcon(Icons.Rounded.Refresh, "Look again", enabled = s.running) { FerryManager.refresh() } })
        LazyColumn(state = list, modifier = Modifier.weight(1f)) {
            item { LargeTitle(SHARE_NAME) }
            item {
                Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                    Radar(active = s.running && s.ready, modifier = Modifier.height(220.dp).fillMaxWidth()) {
                        com.rustyfiles.android.ui.ferry.PeerAvatar(settings.ferryName, s.myId.ifEmpty { settings.ferryName }, "android", 76.dp)
                    }
                    Text(settings.ferryName, style = IosType.title3, color = c.label)
                    Text(
                        when {
                            !settings.ferryEnabled -> "$SHARE_NAME is off"
                            !s.running -> s.problem ?: "Starting…"
                            s.visibility == 0 -> "Receiving off · you can still send"
                            s.visibility == 1 -> "Paired devices can send to you"
                            else -> "Visible to everyone nearby while $SHARE_NAME is open (at most 10 minutes)"
                        },
                        style = IosType.footnote, color = c.secondaryLabel, textAlign = TextAlign.Center,
                        modifier = Modifier.padding(horizontal = 32.dp),
                    )
                    Spacer(Modifier.height(16.dp))
                }
            }
            if (needPermission) item {
                Section(footer = "Android 17 asks before an app may talk to other devices on your Wi-Fi. $SHARE_NAME needs it to find your Mac or PC.") {
                    Cell("Allow Local Network Access", icon = { SettingsIcon(Icons.Rounded.Lock, c.blue) }, titleColor = c.tint, divider = false, onClick = onRequestPermission)
                }
            }
            if (!settings.ferryEnabled) item {
                Box(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
                    PillButton("Turn On $SHARE_NAME", icon = Icons.Rounded.Wifi, modifier = Modifier.fillMaxWidth()) {
                        Prefs.update { it.copy(ferryEnabled = true) }
                        FerryManager.start()
                    }
                }
            } else item {
                Section(header = "Receiving", footer = "$SHARE_NAME works with rustyfiles on Windows, macOS and Linux on the same network (there it is called Ferry), and with other Android phones running this app.") {
                    Box(Modifier.padding(12.dp)) {
                        Segmented(listOf("Off", "Paired Only", "Everyone"), s.visibility, { FerryManager.setVisibility(it) })
                    }
                }
            }
            if (settings.ferryEnabled && s.running) item {
                val sendable = s.peers
                Section(header = "Nearby devices") {
                    if (sendable.isEmpty()) {
                        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 20.dp)) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                androidx.compose.material3.Icon(if (s.ready) Icons.Rounded.Wifi else Icons.Rounded.WifiOff, null, tint = c.secondaryLabel)
                                Spacer(Modifier.width(8.dp))
                                Text(
                                    if (s.ready) "Looking for devices…" else (s.problem ?: "Discovery is not available on this network"),
                                    style = IosType.headline, color = c.label,
                                )
                            }
                            Text(
                                "A Mac or PC shows up here once it is visible to everyone or paired with this phone.",
                                style = IosType.footnote, color = c.secondaryLabel, modifier = Modifier.padding(top = 4.dp, bottom = 8.dp),
                            )
                            HelpStep(1, "Both on the same Wi-Fi (a guest network usually keeps devices apart).")
                            HelpStep(2, "On the Mac, open rustyfiles › Settings › Ferry: while that page is open the Mac is visible to everyone. Or set “Who can see this Mac” to “Everyone (10 minutes)”.")
                            HelpStep(3, "Tap the Mac here, choose Pair and check that both screens show the same code. Paired devices always find each other.")
                            HelpStep(4, "macOS: allow rustyfiles in System Settings › Privacy & Security › Local Network. Windows: allow it through the firewall for private networks.")
                        }
                    } else {
                        FlowRow(Modifier.fillMaxWidth().padding(8.dp), horizontalArrangement = Arrangement.SpaceEvenly) {
                            for (p in sendable) {
                                val running = s.transfers.firstOrNull { it.outgoing && !it.finished && it.peerName == p.name }
                                PeerBubble(p, status = running?.let { "Sending…" } ?: speedLine(p), progress = running?.fraction) { peerMenu = p }
                            }
                        }
                    }
                }
            }
            item {
                Section(header = "No rustyfiles on the other device?", footer = "The Mac or PC opens an address from this phone in Safari or any browser: to download what you share, or only to drop files onto this phone. Nothing to install.") {
                    Cell("Share with a Browser…", subtitle = "Send files from this phone", icon = { SettingsIcon(Icons.Rounded.Language, c.blue) }, titleColor = c.tint, onClick = { pickForBrowser.launch(arrayOf("*/*")) })
                    Cell("Receive from a Browser…", subtitle = "Only take files from the Mac or PC", icon = { SettingsIcon(Icons.Rounded.Download, c.green) }, titleColor = c.tint, divider = false, onClick = { actions.shareWithBrowser(emptyList()) })
                }
            }
            if (s.transfers.isNotEmpty()) item {
                Section(header = "Transfers") {
                    s.transfers.forEach { t ->
                        TransferCard(
                            t,
                            onCancel = { FerryManager.cancel(t) },
                            onDismiss = { FerryManager.dismiss(t) },
                            onShow = { actions.showInBrowse(settings.ferryInbox) },
                        )
                    }
                }
            }
            if (settings.ferryEnabled) item {
                Section(header = "Paired devices", footer = "Paired devices are trusted: their files arrive ${if (settings.ferryAutoAcceptTrusted) "without asking" else "after you accept"}. Pair by comparing a six-digit code on both screens.") {
                    if (s.trusted.isEmpty()) Cell("No paired devices yet", titleColor = c.secondaryLabel)
                    s.trusted.forEach { p ->
                        Cell(
                            p.name,
                            subtitle = listOfNotNull(osName(p.os).takeIf { p.os.isNotEmpty() }, speedLine(p)).joinToString(" · ").ifEmpty { null },
                            icon = { PeerAvatar(p.name, p.id, p.os, 32.dp, true) },
                            onClick = { forget = p },
                        )
                    }
                    Cell("Pair with Address…", icon = { SettingsIcon(Icons.Rounded.Link, c.indigo) }, titleColor = c.tint, onClick = { pairAddress = "" })
                    Cell("Send to Address…", icon = { SettingsIcon(Icons.AutoMirrored.Rounded.Send, c.green) }, titleColor = c.tint, divider = false, onClick = { address = "" })
                }
            }
            if (s.running) item {
                Text(
                    "This device: ${s.address?.let { "$it:${s.port}" } ?: "port ${s.port}"} · ${s.myId}\nFingerprint ${s.fingerprint.chunked(4).take(8).joinToString(" ")}…",
                    style = IosType.caption, color = c.tertiaryLabel, textAlign = TextAlign.Center,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 8.dp),
                )
            }
            item { Spacer(Modifier.height(bottomPadding + 24.dp)) }
        }
    }

    peerMenu?.let { p ->
        ActionSheet(true, p.name, listOfNotNull(osName(p.os), if (p.trusted) "Paired" else "Not paired", speedLine(p)).joinToString(" · "), buildList {
            add(com.rustyfiles.android.ui.components.SheetAction("Send Files…", Icons.AutoMirrored.Rounded.Send) { sendTo = p; pickAddress = null; pick.launch(arrayOf("*/*")) })
            if (!p.trusted) add(com.rustyfiles.android.ui.components.SheetAction("Pair", Icons.Rounded.Lock) { FerryManager.pair(p) })
            add(com.rustyfiles.android.ui.components.SheetAction(if (s.speeds[p.id]?.running == true) "Measuring…" else "Measure Speed", Icons.Rounded.Speed) { FerryManager.measureSpeed(p) })
            if (p.trusted) add(com.rustyfiles.android.ui.components.SheetAction("Forget This Device", Icons.Rounded.Delete, destructive = true) { forget = p })
        }) { peerMenu = null }
    }
    forget?.let { p ->
        IosAlert(
            "Forget “${p.name}”?", "Its files will be asked for again, and it has to be paired again to be trusted.",
            buttons = listOf(AlertButton("Cancel") {}, AlertButton("Forget", bold = true, destructive = true) { FerryManager.forget(p) }),
            onDismiss = { forget = null },
        )
    }
    address?.let { a ->
        IosAlert(
            "Send to Address", "The other device's address and port, as host:port. Another Android phone shows it at the bottom of its $SHARE_NAME screen.",
            field = a, onFieldChange = { address = it }, fieldPlaceholder = "192.168.1.20:52000",
            buttons = listOf(AlertButton("Cancel") {}, AlertButton("Choose Files", bold = true) {
                sendTo = null
                pickAddress = a
                pick.launch(arrayOf("*/*"))
            }),
            onDismiss = { address = null },
        )
    }
    pairAddress?.let { a ->
        IosAlert(
            "Pair with Address", "host:port of the other device.",
            field = a, onFieldChange = { pairAddress = it }, fieldPlaceholder = "192.168.1.20:52000",
            buttons = listOf(AlertButton("Cancel") {}, AlertButton("Pair", bold = true) { FerryManager.pairWithAddress(a) }),
            onDismiss = { pairAddress = null },
        )
    }
}

/** The address a "Send to Address" picker sends to (the picker's result has no other way to carry it). */
internal var pickAddress: String? = null

/** One numbered step of the "nothing found" help. */
@Composable
private fun HelpStep(n: Int, text: String) {
    val c = Ios.colors
    Row(Modifier.fillMaxWidth().padding(vertical = 5.dp)) {
        Box(Modifier.size(20.dp).background(c.tint, CircleShape), contentAlignment = Alignment.Center) {
            Text("$n", style = IosType.caption, color = androidx.compose.ui.graphics.Color.White, fontWeight = FontWeight.SemiBold)
        }
        Spacer(Modifier.width(10.dp))
        Text(text, style = IosType.subhead, color = c.secondaryLabel, modifier = Modifier.weight(1f))
    }
}
