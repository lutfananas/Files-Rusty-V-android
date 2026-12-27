package dev.nexus.desktop.desktop

import android.content.Intent
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.nexus.desktop.R
import dev.nexus.desktop.data.NotificationListener
import dev.nexus.desktop.ui.Glyph
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.NxButton
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.accentColor
import dev.nexus.desktop.ui.glass
import java.time.format.TextStyle
import java.util.Locale
import android.provider.Settings as AndroidSettings

private val CardShape = RoundedCornerShape(26.dp)

/** Three cards above the icons: the day, the music and the phone. */
@Composable
fun Dashboard(desktop: Desktop, compact: Boolean, height: Dp) {
    val cards = @Composable { size: Modifier ->
        DayCard(size) { desktop.toggle(Panel.CALENDAR) }
        MediaCard(desktop, size)
        PhoneCard(size) { desktop.open(InternalApp.MONITOR) }
    }
    if (compact) {
        Row(Modifier.fillMaxWidth().height(height).horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            cards(Modifier.width(300.dp))
        }
    } else {
        Row(Modifier.fillMaxWidth().height(height), horizontalArrangement = Arrangement.spacedBy(16.dp)) { cards(Modifier.weight(1f)) }
    }
}

@Composable
private fun Card(modifier: Modifier, tag: String, onClick: (() -> Unit)?, content: @Composable ColumnScope.() -> Unit) = Column(
    modifier
        .testTag(tag)
        .glass(CardShape, Palette.ink, 0.46f)
        .border(1.dp, Palette.line, CardShape)
        .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
        .fillMaxSize()
        .padding(horizontal = 20.dp, vertical = 16.dp),
    content = content,
)

@Composable
private fun DayCard(modifier: Modifier, onClick: () -> Unit) {
    val now = rememberNow()
    val locale = Locale.getDefault()
    Card(modifier, "card-day", onClick) {
        Text(now.longDate, style = Type.strong, color = Palette.text.copy(alpha = 0.8f), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(now.time, style = Type.display, maxLines = 1)
        Spacer(Modifier.weight(1f))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            (-1L..5L).forEach { i ->
                val day = now.date.plusDays(i)
                Column(
                    Modifier
                        .clip(RoundedCornerShape(11.dp))
                        .background(if (i == 0L) accentColor else Color.Transparent)
                        .padding(horizontal = 7.dp, vertical = 4.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    val ink = if (i == 0L) Palette.ink else Palette.text
                    Text(day.dayOfWeek.getDisplayName(TextStyle.NARROW, locale), style = Type.small, color = ink.copy(alpha = 0.7f))
                    Text("${day.dayOfMonth}", style = Type.small.copy(fontWeight = FontWeight.SemiBold), color = ink)
                }
            }
        }
    }
}

@Composable
private fun MediaCard(desktop: Desktop, modifier: Modifier) {
    val container = LocalContainer.current
    val context = LocalContext.current
    val resumes by desktop.resumes.collectAsStateWithLifecycle()
    val allowed = remember(resumes) { NotificationListener.allowed(context) }
    val now by container.media.now.collectAsStateWithLifecycle()
    val apps by container.apps.apps.collectAsStateWithLifecycle()
    val app = remember(apps, now?.packageName) { apps.find { it.packageName == now?.packageName }?.key }
    Card(modifier, "card-media", app?.let { { desktop.launch(it) } }) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            val shape = RoundedCornerShape(14.dp)
            Box(
                Modifier.size(72.dp).clip(shape).background(Brush.linearGradient(listOf(Color(0xFFFF6FA0), Color(0xFF7A3DF0)))),
                contentAlignment = Alignment.Center,
            ) {
                val art = now?.art
                if (art != null) Image(art, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) else Glyph(Icons.MusicNotesFill, size = 34.dp, tint = Color.White)
            }
            Column(Modifier.weight(1f)) {
                Text(now?.title ?: text(R.string.media), style = Type.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    now?.artist ?: text(if (allowed) R.string.media_nothing else R.string.media_not_allowed),
                    color = Palette.text.copy(alpha = 0.7f),
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Spacer(Modifier.weight(1f))
        if (!allowed) {
            NxButton(text(R.string.allow), primary = true) { desktop.start(Intent(AndroidSettings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) }
        } else {
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceEvenly, Alignment.CenterVertically) {
                val active = now != null
                Transport(Icons.SkipBackFill, text(R.string.media_previous), active) { container.media.previous() }
                Transport(if (now?.playing == true) Icons.PauseFill else Icons.PlayFill, text(if (now?.playing == true) R.string.media_pause else R.string.media_play), active, large = true) { container.media.toggle() }
                Transport(Icons.SkipForwardFill, text(R.string.media_next), active) { container.media.next() }
            }
        }
    }
}

@Composable
private fun Transport(icon: ImageVector, label: String, enabled: Boolean, large: Boolean = false, onClick: () -> Unit) = Box(
    Modifier
        .size(if (large) 54.dp else 44.dp)
        .clip(CircleShape)
        .background(Palette.text.copy(alpha = if (large && enabled) 0.18f else 0f))
        .clickable(enabled = enabled, onClick = onClick)
        .semantics { contentDescription = label },
    contentAlignment = Alignment.Center,
) { Glyph(icon, size = if (large) 26.dp else 22.dp, tint = Palette.text.copy(alpha = if (enabled) 1f else 0.35f)) }

@Composable
private fun PhoneCard(modifier: Modifier, onClick: () -> Unit) {
    val container = LocalContainer.current
    val load by container.system.load.collectAsStateWithLifecycle(null)
    val places by container.files.places.collectAsStateWithLifecycle()
    val battery by container.system.battery.collectAsStateWithLifecycle()
    val storage = places.firstOrNull { it.totalBytes > 0 }
    Card(modifier, "card-phone", onClick) {
        Text(text(R.string.device), style = Type.strong, color = Palette.text.copy(alpha = 0.8f))
        Spacer(Modifier.weight(1f))
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
            Gauge(text(R.string.battery), battery.percent / 100f, "${battery.percent}%", listOf(Color(0xFF5FE39B), Color(0xFF1FB7A6)))
            val used = load?.let { it.ramUsed.toFloat() / it.ramTotal.coerceAtLeast(1) } ?: 0f
            Gauge(text(R.string.memory), used, "${(used * 100).toInt()}%", listOf(Color(0xFFFFC65A), Color(0xFFFF7A4D)))
            val full = storage?.let { 1 - it.freeBytes.toFloat() / it.totalBytes } ?: 0f
            Gauge(text(R.string.storage), full, "${(full * 100).toInt()}%", listOf(Color(0xFF6BB2FF), Color(0xFF8A6BFF)))
        }
        Spacer(Modifier.weight(1f))
    }
}

@Composable
private fun Gauge(label: String, level: Float, value: String, colors: List<Color>) = Column(
    Modifier.semantics { contentDescription = "$label $value" },
    horizontalAlignment = Alignment.CenterHorizontally,
    verticalArrangement = Arrangement.spacedBy(8.dp),
) {
    Box(
        Modifier.size(78.dp).drawBehind {
            val line = 8.dp.toPx()
            val inset = Offset(line / 2, line / 2)
            val area = Size(size.width - line, size.height - line)
            // Open at the bottom, like an instrument.
            drawArc(Palette.text.copy(alpha = 0.14f), 135f, 270f, false, inset, area, style = Stroke(line, cap = StrokeCap.Round))
            if (level > 0.01f) drawArc(Brush.verticalGradient(colors), 135f, 270f * level.coerceIn(0f, 1f), false, inset, area, style = Stroke(line, cap = StrokeCap.Round))
        },
        contentAlignment = Alignment.Center,
    ) { Text(value, style = Type.strong.copy(fontWeight = FontWeight.SemiBold)) }
    Text(label, style = Type.small, color = Palette.text.copy(alpha = 0.7f), maxLines = 1)
}
