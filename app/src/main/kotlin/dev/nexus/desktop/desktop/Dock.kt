package dev.nexus.desktop.desktop

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.nexus.desktop.R
import dev.nexus.desktop.data.NetworkKind
import dev.nexus.desktop.data.NotificationListener
import dev.nexus.desktop.data.Settings
import dev.nexus.desktop.ui.ControlShape
import dev.nexus.desktop.ui.Glyph
import dev.nexus.desktop.ui.IconShape
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.MenuItem
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.accentColor
import dev.nexus.desktop.ui.glass
import dev.nexus.desktop.ui.hoverTint
import dev.nexus.desktop.ui.itemInput
import dev.nexus.windowing.WindowManager

/** Width of the dock at the side, and its height at the bottom of a narrow screen. */
val DOCK = 88.dp
val DOCK_COMPACT = 68.dp

/** Time and state, the pinned and open apps, and the way to all apps: always visible, always one click. */
@Composable
fun Dock(desktop: Desktop, settings: Settings, windows: WindowManager, compact: Boolean) {
    val panel by desktop.panel.collectAsStateWithLifecycle()
    val open = windows.windows.sortedBy { it.id }.map { it.key }
    val items = (settings.pinned + open).distinct()

    @Composable
    fun apps() = items.forEach { k ->
        key(k) { DockIcon(desktop, k, pinned = k in settings.pinned, focused = windows.focused?.key == k, windows, compact) }
    }

    if (compact) {
        Row(
            Modifier.fillMaxWidth().height(DOCK_COMPACT).testTag("dock").glass(RectangleShape, Palette.ink, 0.66f).padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            LauncherButton(panel == Panel.START) { desktop.toggle(Panel.START) }
            Row(Modifier.weight(1f).padding(horizontal = 6.dp).horizontalScroll(rememberScrollState())) { apps() }
            Status(desktop, panel)
            Clock(desktop, panel)
        }
    } else {
        Column(
            Modifier.width(DOCK).fillMaxHeight().testTag("dock").glass(RectangleShape, Palette.ink, 0.66f).padding(vertical = 10.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Clock(desktop, panel)
            Status(desktop, panel)
            Column(
                Modifier.weight(1f).fillMaxWidth().padding(vertical = 8.dp).verticalScroll(rememberScrollState()),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) { apps() }
            DockButton(Icons.HouseFill, text(R.string.show_desktop)) { desktop.showDesktop() }
            LauncherButton(panel == Panel.START) { desktop.toggle(Panel.START) }
        }
    }
}

@Composable
private fun LauncherButton(active: Boolean, onClick: () -> Unit) {
    val label = text(R.string.start)
    Box(
        Modifier
            .size(54.dp)
            .clip(IconShape)
            .background(if (active) Palette.text else Palette.text.copy(alpha = 0.16f))
            .clickable(onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) { Glyph(Icons.DotsNineFill, size = 30.dp, tint = if (active) Palette.ink else Palette.text) }
}

@Composable
private fun DockButton(icon: ImageVector, label: String, onClick: () -> Unit) = Box(
    Modifier.padding(bottom = 8.dp).size(54.dp, 40.dp).clip(ControlShape).clickable(onClick = onClick).semantics { contentDescription = label },
    contentAlignment = Alignment.Center,
) { Glyph(icon, size = 24.dp, tint = Palette.text.copy(alpha = 0.85f)) }

@Composable
private fun DockIcon(desktop: Desktop, target: String, pinned: Boolean, focused: Boolean, windows: WindowManager, compact: Boolean) {
    val internal = InternalApp.ofKey(target)
    val mine = windows.windows.filter { it.key == target }
    val label = targetLabel(target).ifEmpty { mine.firstOrNull()?.title } ?: return
    val anchor = rememberAnchor()
    val menu = buildList {
        mine.forEach { w -> add(MenuItem(w.title, internal?.icon ?: Icons.AppWindow) { desktop.focus(w.id) }) }
        if (mine.isNotEmpty()) add(null)
        if (mine.isEmpty() || internal?.single == false) {
            add(MenuItem(text(if (mine.isEmpty()) R.string.open else R.string.open_new), Icons.Plus) { desktop.launch(target) })
        }
        if (!target.startsWith(Desktop.OTHER)) {
            add(MenuItem(text(if (pinned) R.string.unpin else R.string.pin), if (pinned) Icons.PushPinSlash else Icons.PushPin) { desktop.togglePin(target) })
        }
        if (mine.isNotEmpty()) add(MenuItem(text(R.string.close), Icons.X) { mine.forEach { desktop.close(it.id) } })
    }
    Box(
        Modifier
            .size(if (compact) 58.dp else DOCK, if (compact) DOCK_COMPACT else 66.dp)
            // The mark sits at the outer edge of the dock, away from the icon.
            .drawBehind {
                if (mine.isEmpty()) return@drawBehind
                val long = (if (focused) 26.dp else 7.dp).toPx()
                val thin = 4.dp.toPx()
                val s = if (compact) Size(long, thin) else Size(thin, long)
                val at = if (compact) Offset((size.width - long) / 2, size.height - thin) else Offset(0f, (size.height - long) / 2)
                drawRoundRect(if (focused) Palette.text else Palette.muted, at, s, CornerRadius(thin / 2))
            }
            .anchor(anchor)
            .semantics { contentDescription = label }
            .itemInput(target, onClick = { desktop.activate(target) }, onOpen = {}, onMenu = { desktop.showMenu(menu, anchor.toRoot(it)) }),
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.clip(IconShape).hoverTint()) { TargetIcon(target, if (compact) 46.dp else 54.dp) }
    }
}

@Composable
private fun Clock(desktop: Desktop, panel: Panel?) {
    val now = rememberNow()
    val notifications by NotificationListener.active.collectAsStateWithLifecycle()
    val accent = accentColor
    StatusButton(text(R.string.notifications_and_calendar), panel == Panel.CALENDAR, { desktop.toggle(Panel.CALENDAR) }) {
        Box {
            Text(now.clock, style = Type.title.copy(fontSize = 19.sp, fontWeight = FontWeight.SemiBold), maxLines = 1)
            if (notifications.isNotEmpty()) {
                Box(Modifier.align(Alignment.TopEnd).offset(9.dp, (-1).dp).size(8.dp).background(accent, CircleShape))
            }
        }
    }
}

@Composable
private fun Status(desktop: Desktop, panel: Panel?) {
    val container = LocalContainer.current
    val network by container.system.network.collectAsStateWithLifecycle()
    val battery by container.system.battery.collectAsStateWithLifecycle()
    val tasks by container.tasks.running.collectAsStateWithLifecycle()
    StatusButton(text(R.string.quick_settings), panel == Panel.CONTROL, { desktop.toggle(Panel.CONTROL) }) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
            Glyph(
                when (network) {
                    NetworkKind.WIFI -> Icons.WifiHigh
                    NetworkKind.NONE -> Icons.WifiSlash
                    else -> Icons.DeviceMobile
                },
                size = 16.dp,
            )
            val task = tasks.firstOrNull()
            if (task != null) {
                Text(task.progress.fraction?.let { "${(it * 100).toInt()}%" } ?: "…", style = Type.small, color = accentColor)
            } else {
                Text("${battery.percent}%", style = Type.small.copy(fontWeight = FontWeight.Medium), color = if (battery.charging) Palette.good else Palette.text, maxLines = 1)
            }
        }
    }
}

@Composable
private fun StatusButton(label: String, active: Boolean, onClick: () -> Unit, content: @Composable () -> Unit) = Box(
    Modifier
        .clip(ControlShape)
        .background(if (active) Palette.text.copy(alpha = 0.16f) else Color.Transparent)
        .clickable(onClick = onClick)
        .semantics { contentDescription = label }
        .padding(horizontal = 11.dp, vertical = 6.dp),
    contentAlignment = Alignment.Center,
) { content() }
