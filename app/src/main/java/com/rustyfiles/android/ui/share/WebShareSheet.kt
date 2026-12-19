package com.rustyfiles.android.ui.share

import com.rustyfiles.android.SHARE_NAME
import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Laptop
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rustyfiles.android.data.Notice
import com.rustyfiles.android.data.Operations
import com.rustyfiles.android.ferry.FerryManager
import com.rustyfiles.android.share.WebShare
import com.rustyfiles.android.share.WebShareServer
import com.rustyfiles.android.ui.LocalAppActions
import com.rustyfiles.android.ui.browse.PageSheet
import com.rustyfiles.android.ui.components.Cell
import com.rustyfiles.android.ui.components.PillButton
import com.rustyfiles.android.ui.components.Section
import com.rustyfiles.android.ui.components.SettingsIcon
import com.rustyfiles.android.ui.components.iosTap
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType

/**
 * Share with a browser: for a Mac or PC without rustyfiles. The phone shows an address; the other device opens it in Safari or any
 * browser, downloads the files and can drop files back. Sharing lasts while this sheet is open.
 */
@Composable
fun WebShareSheet(paths: List<String>, onDismiss: () -> Unit, autoStart: Boolean = true) {
    val ctx = LocalContext.current
    val c = Ios.colors
    val actions = LocalAppActions.current
    val s by WebShare.state.collectAsState()
    DisposableEffect(paths) {
        if (autoStart) WebShare.start(ctx, paths)
        onDispose { if (autoStart) WebShare.stop(ctx) }
    }
    val receiveOnly = paths.isEmpty() && s.items.isEmpty()
    PageSheet(if (receiveOnly) "Receive from a Browser" else "Share with a Browser", onDismiss) {
        Column {
            Column(Modifier.fillMaxWidth().padding(top = 12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Box(
                    Modifier.size(84.dp).clip(CircleShape).background(Brush.linearGradient(listOf(Color(0xFF5AC8FA), c.tint))),
                    contentAlignment = Alignment.Center,
                ) { Icon(if (receiveOnly) Icons.Rounded.Download else Icons.Rounded.Laptop, null, tint = Color.White, modifier = Modifier.size(44.dp)) }
                Spacer(Modifier.height(14.dp))
                Text(if (receiveOnly) "Receive from your Mac or PC" else "Open on your Mac or PC", style = IosType.title3, color = c.label)
                Text(
                    if (receiveOnly) "Nothing is shared from this phone: the page only takes files. Type this address in Safari, Chrome or any browser."
                    else "No app needed there: type this address in Safari, Chrome or any browser.",
                    style = IosType.footnote, color = c.secondaryLabel, textAlign = TextAlign.Center,
                    modifier = Modifier.padding(horizontal = 32.dp, vertical = 4.dp),
                )
            }
            Spacer(Modifier.height(16.dp))
            val url = s.url
            if (url != null) {
                Row(
                    Modifier.padding(horizontal = 16.dp).fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(c.card)
                        .iosTap({
                            ctx.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText("rustyfiles address", url))
                            Operations.notify(Notice("Address copied"))
                        }).padding(horizontal = 16.dp, vertical = 14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        url.removePrefix("http://"), color = c.tint, fontSize = 20.sp, fontWeight = FontWeight.SemiBold,
                        fontFamily = FontFamily.Monospace, modifier = Modifier.weight(1f),
                    )
                    Icon(Icons.Rounded.ContentCopy, "Copy", tint = c.secondaryLabel, modifier = Modifier.size(20.dp))
                }
            } else {
                Text(
                    s.problem ?: "Starting…", style = IosType.subhead, color = if (s.problem != null) c.red else c.secondaryLabel,
                    textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth().padding(horizontal = 24.dp),
                )
            }
            Spacer(Modifier.height(8.dp))
            if (FerryManager.needsLocalNetworkPermission(ctx)) {
                Section(footer = "Android 17 lets other devices on your Wi-Fi reach this phone only with local network access.") {
                    Cell("Local network access is off", icon = { SettingsIcon(Icons.Rounded.Lock, c.red) }, divider = false)
                }
            }
            Section(header = "How to") {
                Column(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Step(1, "Put the Mac and this phone on the same Wi-Fi.")
                    Step(2, "On the Mac, open Safari and type the address above (the letters after the / are its key).")
                    Step(3, if (receiveOnly) "Drop files on the page, or click it to choose them. They arrive here, in ${shortInbox()}."
                        else "Click a file to download it, or Download All. Drop files on the page to send them to this phone.")
                    Step(4, "Keep this sheet open until you're done. Closing it stops sharing.")
                }
            }
            Section(header = "Activity", footer = "Files from the browser go to ${shortInbox()}. The connection is plain HTTP on your Wi-Fi: use it on networks you trust.") {
                if (!receiveOnly) Cell(
                    "Shared", subtitle = "${s.items.size} item${if (s.items.size == 1) "" else "s"}",
                    trailing = { Text("${s.downloads} download${if (s.downloads == 1) "" else "s"}", style = IosType.subhead, color = c.secondaryLabel) },
                    divider = s.received.isNotEmpty(),
                )
                if (receiveOnly && s.received.isEmpty()) Cell("Waiting for files…", titleColor = c.secondaryLabel, divider = false)
                s.received.forEachIndexed { i, f ->
                    Cell(
                        f.name, subtitle = "Received · ${WebShareServer.human(f.length())}",
                        icon = { SettingsIcon(Icons.Rounded.Download, c.green) },
                        divider = i < s.received.lastIndex,
                        onClick = { onDismiss(); actions.showInBrowse(f.parent ?: return@Cell) },
                    )
                }
            }
            Box(Modifier.padding(16.dp)) {
                PillButton("Stop Sharing", modifier = Modifier.fillMaxWidth(), filled = false, color = c.red) { onDismiss() }
            }
            Spacer(Modifier.height(24.dp))
        }
    }
}

private fun shortInbox(): String = com.rustyfiles.android.data.Prefs.settings.value.ferryInbox.substringAfter("/emulated/0/", "").ifEmpty { "Download/$SHARE_NAME" }

@Composable
private fun Step(n: Int, text: String) {
    val c = Ios.colors
    Row {
        Box(Modifier.size(20.dp).background(c.tint, CircleShape), contentAlignment = Alignment.Center) {
            Text("$n", style = IosType.caption, color = Color.White, fontWeight = FontWeight.SemiBold)
        }
        Spacer(Modifier.width(10.dp))
        Text(text, style = IosType.subhead, color = c.secondaryLabel, modifier = Modifier.weight(1f))
    }
}
