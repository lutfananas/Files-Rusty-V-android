package dev.nexus.desktop.desktop

import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.nexus.desktop.R
import dev.nexus.desktop.data.DesktopItem
import dev.nexus.desktop.data.Settings
import dev.nexus.desktop.ui.ControlShape
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.Level
import dev.nexus.desktop.ui.MenuItem
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.PanelShape
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.backgroundMenu
import dev.nexus.desktop.ui.glass
import dev.nexus.desktop.ui.hoverTint
import dev.nexus.desktop.ui.itemInput
import dev.nexus.engine.FileKind
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

private val CELL_W = 92.dp
private val CELL_H = 96.dp
private val EDGE = 12.dp

/** Everything behind the windows: shortcuts, widgets and the desktop menu. */
@Composable
fun DesktopSurface(desktop: Desktop, settings: Settings) {
    val container = LocalContainer.current
    val anchor = rememberAnchor()
    val menu = listOf(
        MenuItem(text(R.string.menu_open_files), Icons.Folder) { desktop.open(InternalApp.FILES) },
        MenuItem(text(R.string.menu_new_text), Icons.PencilSimple) { desktop.open(InternalApp.EDITOR) },
        null,
        MenuItem(text(if (settings.showWidgets) R.string.menu_hide_widgets else R.string.menu_show_widgets), if (settings.showWidgets) Icons.EyeSlash else Icons.Eye) {
            container.settings.update { it.copy(showWidgets = !it.showWidgets) }
        },
        MenuItem(text(R.string.menu_personalise), Icons.Image) { desktop.open(InternalApp.SETTINGS) },
        MenuItem(text(R.string.app_monitor), Icons.Cpu) { desktop.open(InternalApp.MONITOR) },
    )
    Box(Modifier.fillMaxSize().anchor(anchor).backgroundMenu { desktop.showMenu(menu, anchor.toRoot(it)) })
    BoxWithConstraints(Modifier.fillMaxSize().padding(EDGE)) {
        val columns = (maxWidth / CELL_W).toInt().coerceAtLeast(1)
        val rows = (maxHeight / CELL_H).toInt().coerceAtLeast(1)
        // Items that do not fit after a rotation move to free cells; the stored place stays as it was.
        val cells = remember(settings.desktop, columns, rows) { arrange(settings.desktop, columns, rows) }
        cells.forEach { (item, cell) ->
            key(item.target) { Shortcut(desktop, item, cell.first, cell.second, columns, rows) }
        }
        if (settings.showWidgets && maxWidth >= 640.dp && maxHeight >= 300.dp) {
            Widgets(Modifier.align(Alignment.TopEnd).padding(4.dp))
        }
    }
}

internal fun arrange(items: List<DesktopItem>, columns: Int, rows: Int): List<Pair<DesktopItem, Pair<Int, Int>>> {
    val taken = mutableSetOf<Pair<Int, Int>>()
    val (fit, rest) = items.partition { it.column < columns && it.row < rows && taken.add(it.column to it.row) }
    val free = (0 until columns).asSequence().flatMap { c -> (0 until rows).asSequence().map { c to it } }.filter { it !in taken }
    return fit.map { it to (it.column to it.row) } + rest.asSequence().zip(free)
}

@Composable
private fun Shortcut(desktop: Desktop, item: DesktopItem, column: Int, row: Int, columns: Int, rows: Int) {
    val container = LocalContainer.current
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val anchor = rememberAnchor()
    val target = item.target
    val file = target.startsWith(DesktopItem.FILE)
    val path = target.removePrefix(DesktopItem.FILE)
    val kind by produceState(FileKind.OTHER, target) {
        if (file) value = runCatching { container.engine.stat(path).kind }.getOrDefault(FileKind.OTHER)
    }
    var moving by remember { mutableStateOf(false) }
    var delta by remember(column, row) { mutableStateOf(Offset.Zero) }

    fun open() {
        if (!file) {
            desktop.launch(target)
        } else {
            scope.launch {
                runCatching { container.engine.stat(path) }.onSuccess(desktop::openFile).onFailure { desktop.say(R.string.error_not_found) }
            }
        }
    }

    val menu = listOf(
        MenuItem(text(R.string.open), Icons.ArrowSquareOut) { open() },
        MenuItem(text(R.string.remove_from_desktop), Icons.X) { desktop.removeFromDesktop(target) },
    )
    Column(
        Modifier
            .offset(CELL_W * column, CELL_H * row)
            .graphicsLayer {
                translationX = delta.x
                translationY = delta.y
                alpha = if (moving) 0.8f else 1f
            }
            .size(CELL_W, CELL_H)
            .padding(2.dp)
            .clip(ControlShape)
            .anchor(anchor)
            .hoverTint()
            .itemInput(
                key = target,
                onClick = { if (it.touch) open() },
                onOpen = ::open,
                onMenu = { desktop.showMenu(menu, anchor.toRoot(it)) },
                onDrag = { moving = true },
            )
            .pointerInput(moving, column, row) {
                if (!moving) return@pointerInput
                detectDragGestures(
                    onDragEnd = {
                        with(density) {
                            val c = (column + (delta.x / CELL_W.toPx()).roundToInt()).coerceIn(0, columns - 1)
                            val r = (row + (delta.y / CELL_H.toPx()).roundToInt()).coerceIn(0, rows - 1)
                            if (c == column && r == row) delta = Offset.Zero else desktop.placeOnDesktop(target, c, r)
                        }
                        moving = false
                    },
                    onDragCancel = { moving = false; delta = Offset.Zero },
                ) { change, amount ->
                    change.consume()
                    delta += amount
                }
            }
            .padding(top = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        TargetIcon(target, 44.dp, kind)
        Text(
            targetLabel(target),
            Modifier.padding(horizontal = 4.dp),
            style = Type.small.copy(shadow = Shadow(Color.Black.copy(alpha = 0.7f), Offset(0f, 1f), 4f)),
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun Widgets(modifier: Modifier) {
    val container = LocalContainer.current
    val now = rememberNow()
    val load by container.system.load.collectAsStateWithLifecycle(null)
    val places by container.files.places.collectAsStateWithLifecycle()
    Column(modifier.width(224.dp).glass(PanelShape, opacity = 0.6f).border(1.dp, Palette.line, PanelShape).padding(16.dp)) {
        Text(now.time, style = Type.display)
        Text(now.longDate, color = Palette.muted, modifier = Modifier.padding(bottom = 14.dp))
        load?.let {
            Meter(text(R.string.memory), bytes(it.ramUsed), it.ramUsed.toFloat() / it.ramTotal.coerceAtLeast(1))
        }
        places.firstOrNull { it.totalBytes > 0 }?.let {
            Meter(text(R.string.storage), text(R.string.free_space, bytes(it.freeBytes)), 1 - it.freeBytes.toFloat() / it.totalBytes)
        }
    }
}

@Composable
private fun Meter(label: String, value: String, level: Float) {
    Column(Modifier.padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
        Row {
            Text(label, Modifier.weight(1f), style = Type.small, color = Palette.muted)
            Text(value, style = Type.small)
        }
        Level(level, label)
    }
}
