package dev.nexus.desktop.desktop

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.nexus.desktop.R
import dev.nexus.desktop.data.NetworkKind
import dev.nexus.desktop.data.NotificationListener
import dev.nexus.desktop.data.Settings
import dev.nexus.desktop.ui.ControlShape
import dev.nexus.desktop.ui.Glyph
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.MenuItem
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.accentColor
import dev.nexus.desktop.ui.glass
import dev.nexus.desktop.ui.hoverTint
import dev.nexus.desktop.ui.itemInput
import dev.nexus.windowing.WindowManager
import kotlinx.coroutines.launch

@Composable
fun Taskbar(desktop: Desktop, settings: Settings, windows: WindowManager) {
    val panel by desktop.panel.collectAsStateWithLifecycle()
    val external by desktop.external.collectAsStateWithLifecycle()
    val open = windows.windows.sortedBy { it.id }.mapNotNull { InternalApp.ofName(it.app)?.key }
    val items = (settings.pinned + open + external).distinct()
    BoxWithConstraints(
        Modifier
            .fillMaxWidth()
            .height(TASKBAR_HEIGHT)
            .testTag("taskbar")
            .glass(RectangleShape, Palette.ink, 0.78f)
            .drawBehind { drawLine(Palette.line, Offset.Zero, Offset(size.width, 0f), 1.dp.toPx()) },
    ) {
        val narrow = maxWidth < 560.dp
        Row(Modifier.fillMaxHeight().padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            StartButton(panel == Panel.START) { desktop.toggle(Panel.START) }
            Box(Modifier.padding(horizontal = 6.dp).size(1.dp, 22.dp).background(Palette.line))
            Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                items.forEach { k ->
                    key(k) {
                        TaskButton(
                            desktop,
                            target = k,
                            pinned = k in settings.pinned,
                            running = k in open || k in external,
                            focused = windows.focused?.app?.let(InternalApp::ofName)?.key == k,
                            windows = windows,
                        )
                    }
                }
            }
            Tray(desktop, panel, narrow)
        }
    }
}

@Composable
private fun StartButton(active: Boolean, onClick: () -> Unit) {
    val label = text(R.string.start)
    val accent = accentColor
    Box(
        Modifier
            .size(40.dp)
            .clip(ControlShape)
            .background(if (active) accent.copy(alpha = 0.16f) else Palette.ink.copy(alpha = 0f))
            .clickable(onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        // The mark of the app icon: two uprights and an accent diagonal.
        Box(
            Modifier.size(18.dp).drawBehind {
                val bar = Size(size.width * 0.23f, size.height)
                drawRect(Palette.text, Offset.Zero, bar)
                drawRect(Palette.text, Offset(size.width - bar.width, 0f), bar)
                val d = Path().apply {
                    lineTo(size.width * 0.29f, 0f)
                    lineTo(size.width, size.height)
                    lineTo(size.width * 0.71f, size.height)
                    close()
                }
                drawPath(d, accent)
            },
        )
    }
}

@Composable
private fun TaskButton(desktop: Desktop, target: String, pinned: Boolean, running: Boolean, focused: Boolean, windows: WindowManager) {
    val container = LocalContainer.current
    val scope = rememberCoroutineScope()
    val label = targetLabel(target)
    if (label.isEmpty()) return
    val anchor = rememberAnchor()
    val accent = accentColor
    val internal = InternalApp.ofKey(target)
    val mine = windows.windows.filter { it.app == internal?.name }
    val menu = buildList {
        mine.forEach { w -> add(MenuItem(w.title, internal?.icon) { desktop.focus(w.id) }) }
        if (mine.isNotEmpty()) add(null)
        if (internal == null || !internal.single) add(MenuItem(text(R.string.open_new), Icons.Plus) { desktop.launch(target) })
        if (internal == null) add(MenuItem(text(R.string.open_split), Icons.Columns) { desktop.launch(target, split = true) })
        add(MenuItem(text(if (pinned) R.string.unpin else R.string.pin), if (pinned) Icons.PushPinSlash else Icons.PushPin) { desktop.togglePin(target) })
        if (mine.isNotEmpty()) {
            add(MenuItem(text(R.string.close), Icons.X) { mine.forEach { desktop.close(it.id) } })
        } else if (running) {
            val root = container.settings.current.rootMode
            add(
                MenuItem(text(if (root) R.string.force_stop else R.string.remove_from_taskbar), Icons.X) {
                    desktop.forgetExternal(target)
                    val pkg = container.apps.find(target)?.packageName
                    if (root && pkg != null) scope.launch { container.root.forceStop(pkg) }
                },
            )
        }
    }
    Box(
        Modifier
            .size(44.dp, 40.dp)
            .clip(ControlShape)
            .background(if (focused) Palette.text.copy(alpha = 0.10f) else Palette.ink.copy(alpha = 0f))
            .anchor(anchor)
            .semantics { contentDescription = label }
            .hoverTint()
            .itemInput(target, onClick = { desktop.activate(target) }, onOpen = {}, onMenu = { desktop.showMenu(menu, anchor.toRoot(it)) })
            .drawBehind {
                if (!running) return@drawBehind
                val w = (if (focused) 18.dp else 6.dp).toPx()
                val h = 3.dp.toPx()
                drawRoundRect(if (focused) accent else Palette.muted, Offset((size.width - w) / 2, size.height - h), Size(w, h), CornerRadius(h / 2))
            },
        contentAlignment = Alignment.Center,
    ) { TargetIcon(target, 26.dp) }
}

@Composable
private fun Tray(desktop: Desktop, panel: Panel?, narrow: Boolean) {
    val container = LocalContainer.current
    val network by container.system.network.collectAsStateWithLifecycle()
    val battery by container.system.battery.collectAsStateWithLifecycle()
    val volume by container.system.volume.collectAsStateWithLifecycle()
    val notifications by NotificationListener.active.collectAsStateWithLifecycle()
    val tasks by container.tasks.running.collectAsStateWithLifecycle()
    val now = rememberNow()

    @Composable
    fun group(target: Panel, label: String, content: @Composable () -> Unit) = Row(
        Modifier
            .height(40.dp)
            .clip(ControlShape)
            .background(if (panel == target) accentColor.copy(alpha = 0.16f) else Palette.ink.copy(alpha = 0f))
            .clickable { desktop.toggle(target) }
            .semantics { contentDescription = label }
            .padding(horizontal = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) { content() }

    group(Panel.CONTROL, text(R.string.quick_settings)) {
        tasks.firstOrNull()?.let { t ->
            Text(t.progress.fraction?.let { "${(it * 100).toInt()}%" } ?: "…", style = Type.small, color = accentColor)
        }
        if (!narrow) {
            Glyph(
                when (network) {
                    NetworkKind.WIFI -> Icons.WifiHigh
                    NetworkKind.NONE -> Icons.WifiSlash
                    else -> Icons.DeviceMobile
                },
                size = 16.dp,
            )
            Glyph(if (volume == 0f) Icons.SpeakerSlash else Icons.SpeakerHigh, size = 16.dp)
        }
        Glyph(if (battery.charging) Icons.BatteryCharging else Icons.BatteryHigh, size = 18.dp)
        Text("${battery.percent}%", style = Type.small)
    }
    group(Panel.CALENDAR, text(R.string.notifications_and_calendar)) {
        Column(horizontalAlignment = Alignment.End) {
            Text(now.time, style = Type.small, textAlign = TextAlign.End, maxLines = 1)
            if (!narrow) Text(now.shortDate, style = Type.small, color = Palette.muted, maxLines = 1)
        }
        if (notifications.isNotEmpty()) {
            Text(
                "${notifications.size.coerceAtMost(99)}",
                Modifier.background(accentColor, ControlShape).padding(horizontal = 5.dp, vertical = 1.dp),
                style = Type.small,
                color = Palette.ink,
            )
        }
    }
    val label = text(R.string.show_desktop)
    Box(
        Modifier.padding(start = 4.dp).fillMaxHeight().width(12.dp).clickable { desktop.showDesktop() }.semantics { contentDescription = label },
        contentAlignment = Alignment.CenterStart,
    ) { Box(Modifier.size(1.dp, 22.dp).background(Palette.line)) }
}
