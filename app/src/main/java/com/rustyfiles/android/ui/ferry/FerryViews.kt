package com.rustyfiles.android.ui.ferry

import com.rustyfiles.android.SHARE_NAME
import com.rustyfiles.android.ui.components.dialogFill
import com.rustyfiles.android.ui.components.glass
import com.rustyfiles.android.ui.components.liquidGlass
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Computer
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.Laptop
import androidx.compose.material.icons.rounded.PhoneAndroid
import androidx.compose.material.icons.rounded.Verified
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rustyfiles.android.data.Format
import com.rustyfiles.android.ferry.Peer
import com.rustyfiles.android.ferry.Transfer
import com.rustyfiles.android.ui.components.iosTap
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType

private val gradients = listOf(
    listOf(Color(0xFFFF9F0A), Color(0xFFFF375F)),
    listOf(Color(0xFF64D2FF), Color(0xFF0A84FF)),
    listOf(Color(0xFF30D158), Color(0xFF00A86B)),
    listOf(Color(0xFFBF5AF2), Color(0xFF5E5CE6)),
    listOf(Color(0xFFFFD60A), Color(0xFFFF9F0A)),
    listOf(Color(0xFFFF6A1A), Color(0xFFD9480F)),
)

fun osIcon(os: String): ImageVector = when (os.lowercase()) {
    "windows" -> Icons.Rounded.Computer
    "macos" -> Icons.Rounded.Laptop
    "linux" -> Icons.Rounded.Computer
    "android" -> Icons.Rounded.PhoneAndroid
    else -> Icons.Rounded.Computer
}

fun osName(os: String): String = when (os.lowercase()) {
    "windows" -> "Windows"
    "macos" -> "macOS"
    "linux" -> "Linux"
    "android" -> "Android"
    "" -> "Device"
    else -> os
}

/** A device's round avatar: its initials on a gradient picked from its id, with its kind of device in a badge. */
@Composable
fun PeerAvatar(name: String, id: String, os: String, size: Dp, trusted: Boolean = false) {
    val g = gradients[(id.hashCode() and 0x7fffffff) % gradients.size]
    // letters only: "Pixel 10 Pro" is PP, "Özer's PC" is ÖP
    val initials = name.split(' ', '-', '_').filter { it.firstOrNull()?.isLetter() == true }.take(2).joinToString("") { it.first().uppercase() }.ifEmpty { "?" }
    Box(Modifier.size(size)) {
        Box(
            Modifier.size(size).shadow(6.dp, CircleShape).clip(CircleShape).background(Brush.linearGradient(g)),
            contentAlignment = Alignment.Center,
        ) {
            Text(initials, color = Color.White, fontWeight = FontWeight.SemiBold, fontSize = (size.value * 0.36f).sp)
        }
        Box(
            Modifier.align(Alignment.BottomEnd).size(size * 0.36f).clip(CircleShape).background(Ios.colors.card).padding(3.dp),
            contentAlignment = Alignment.Center,
        ) {
            Icon(if (trusted) Icons.Rounded.Verified else osIcon(os), null, tint = if (trusted) Ios.colors.blue else Ios.colors.secondaryLabel, modifier = Modifier.size(size * 0.24f))
        }
    }
}

/** A device as AirDrop shows it: avatar over its name and a line of state (OS, paired, speed or a transfer's progress). */
@Composable
fun PeerBubble(peer: Peer, status: String? = null, progress: Float? = null, onClick: () -> Unit) {
    val c = Ios.colors
    Column(Modifier.width(96.dp).iosTap(onClick).padding(vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(contentAlignment = Alignment.Center) {
            if (progress != null) {
                Canvas(Modifier.size(74.dp)) {
                    drawArc(c.fill, 0f, 360f, false, style = Stroke(4.dp.toPx()))
                    drawArc(c.blue, -90f, 360f * progress, false, style = Stroke(4.dp.toPx(), cap = StrokeCap.Round))
                }
            }
            PeerAvatar(peer.name, peer.id, peer.os, 64.dp, peer.trusted)
        }
        Spacer(Modifier.height(6.dp))
        Text(peer.name, style = IosType.footnote.copy(fontWeight = FontWeight.Medium), color = c.label, maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
        Text(status ?: osName(peer.os), style = IosType.caption2, color = if (status != null) c.blue else c.secondaryLabel, maxLines = 1, textAlign = TextAlign.Center)
    }
}

/** The radar: rings that grow out of this phone while Ferry looks for devices. */
@Composable
fun Radar(active: Boolean, modifier: Modifier = Modifier, center: @Composable () -> Unit) {
    val c = Ios.colors
    val t = rememberInfiniteTransition(label = "radar")
    val p by t.animateFloat(0f, 1f, infiniteRepeatable(tween(2600, easing = LinearEasing), RepeatMode.Restart), label = "p")
    Box(modifier, contentAlignment = Alignment.Center) {
        Canvas(Modifier.size(220.dp)) {
            val r = size.minDimension / 2
            if (active) {
                for (i in 0 until 3) {
                    val f = (p + i / 3f) % 1f
                    drawCircle(c.tint.copy(alpha = (1f - f) * 0.35f), radius = r * (0.3f + 0.7f * f), center = Offset(size.width / 2, size.height / 2), style = Stroke(1.5.dp.toPx()))
                }
            }
            drawCircle(c.tint.copy(alpha = 0.08f), radius = r * 0.42f)
        }
        center()
    }
}

/** A transfer's card: who, what, a progress bar, and Cancel / Show. */
@Composable
fun TransferCard(t: Transfer, onCancel: () -> Unit, onDismiss: () -> Unit, onShow: () -> Unit) {
    val c = Ios.colors
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(t.title, style = IosType.subhead.copy(fontWeight = FontWeight.SemiBold), color = c.label, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val state = when {
                    !t.finished && t.total > 0 -> "${if (t.outgoing) "To" else "From"} ${t.peerName} · ${Format.size(t.done)} of ${Format.size(t.total)}"
                    !t.finished -> "${if (t.outgoing) "Waiting for" else "From"} ${t.peerName}…"
                    t.ok -> if (t.outgoing) "Sent to ${t.peerName}" else "Received from ${t.peerName}"
                    t.cancelled -> "Cancelled"
                    else -> t.error ?: "Failed"
                }
                Text(state, style = IosType.footnote, color = if (t.finished && !t.ok && !t.cancelled) c.red else c.secondaryLabel, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            if (t.finished && t.ok && !t.outgoing) {
                Icon(Icons.Rounded.Folder, "Show", tint = c.tint, modifier = Modifier.padding(start = 8.dp).size(26.dp).iosTap(onShow))
            }
            Icon(Icons.Rounded.Close, if (t.finished) "Dismiss" else "Cancel", tint = c.secondaryLabel, modifier = Modifier.padding(start = 8.dp).size(24.dp).iosTap(if (t.finished) onDismiss else onCancel))
        }
        if (!t.finished) {
            Spacer(Modifier.height(8.dp))
            LinearProgressIndicator(
                progress = { t.fraction },
                color = c.blue, trackColor = c.fill, strokeCap = StrokeCap.Round, gapSize = 0.dp, drawStopIndicator = {},
                modifier = Modifier.fillMaxWidth().height(5.dp).clip(RoundedCornerShape(3.dp)),
            )
        }
    }
}

/** The offer of another device, as AirDrop asks: who, what, Decline / Accept. */
@Composable
fun OfferCard(name: String, id: String, os: String, trusted: Boolean, what: String, detail: String, onDecline: () -> Unit, onAccept: () -> Unit) {
    val c = Ios.colors
    Column(
        Modifier.widthIn(max = 360.dp).fillMaxWidth().liquidGlass(RoundedCornerShape(36.dp), tint = c.dialogFill(true)).padding(22.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(SHARE_NAME, style = IosType.footnote.copy(fontWeight = FontWeight.SemiBold), color = c.secondaryLabel)
        Spacer(Modifier.height(14.dp))
        PeerAvatar(name, id, os, 72.dp, trusted)
        Spacer(Modifier.height(12.dp))
        Text("“$name” would like to share", style = IosType.subhead, color = c.secondaryLabel, textAlign = TextAlign.Center)
        Text(what, style = IosType.headline, color = c.label, textAlign = TextAlign.Center, maxLines = 3, overflow = TextOverflow.Ellipsis)
        Text(detail, style = IosType.footnote, color = c.secondaryLabel, textAlign = TextAlign.Center)
        if (!trusted) {
            Spacer(Modifier.height(6.dp))
            Text("Not a paired device", style = IosType.caption, color = c.yellow)
        }
        Spacer(Modifier.height(18.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Box(Modifier.weight(1f).height(50.dp).glass(CircleShape, tint = c.fill).clip(CircleShape).iosTap(onDecline), contentAlignment = Alignment.Center) {
                Text("Decline", style = IosType.headline, color = c.label)
            }
            Box(Modifier.weight(1f).height(50.dp).glass(CircleShape, tint = c.tint).clip(CircleShape).iosTap(onAccept), contentAlignment = Alignment.Center) {
                Text("Accept", style = IosType.headline, color = Color.White)
            }
        }
    }
}
