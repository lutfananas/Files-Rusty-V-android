package dev.nexus.desktop.apps

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.nexus.desktop.R
import dev.nexus.desktop.data.FileIndex
import dev.nexus.desktop.data.Load
import dev.nexus.desktop.desktop.LocalContainer
import dev.nexus.desktop.desktop.bytes
import dev.nexus.desktop.desktop.kindIcon
import dev.nexus.desktop.desktop.text
import dev.nexus.desktop.ui.ControlShape
import dev.nexus.desktop.ui.Glyph
import dev.nexus.desktop.ui.IconAction
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.Level
import dev.nexus.desktop.ui.NxButton
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.PanelShape
import dev.nexus.desktop.ui.Section
import dev.nexus.desktop.ui.Segmented
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.accentColor
import dev.nexus.engine.FileKind
import dev.nexus.engine.StorageStats
import kotlinx.coroutines.delay
import java.util.Locale

private const val HISTORY = 60

@Composable
fun Monitor() {
    var storage by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Segmented(listOf(false to text(R.string.performance), true to text(R.string.storage)), storage) { storage = it }
        if (storage) Storage() else Performance()
    }
}

@Composable
private fun Performance() {
    val container = LocalContainer.current
    val battery by container.system.battery.collectAsStateWithLifecycle()
    var load by remember { mutableStateOf<Load?>(null) }
    val ram = remember { mutableStateListOf<Float>() }
    val cpu = remember { mutableStateListOf<Float>() }
    LaunchedEffect(Unit) {
        container.system.load.collect { l ->
            load = l
            ram.push(l.ramUsed.toFloat() / l.ramTotal.coerceAtLeast(1))
            cpuLevel(l)?.let(cpu::push)
        }
    }
    val l = load ?: return
    val level = cpuLevel(l)

    Pair({
        Card(text(R.string.memory), "${bytes(l.ramUsed)} / ${bytes(l.ramTotal)}") { Graph(ram, text(R.string.memory)) }
    }, {
        // Without root Android hides the real load, so the label says what is measured instead.
        Card(text(if (l.cpu != null) R.string.cpu_load else R.string.cpu_clock), level?.let { "${(it * 100).toInt()}%" } ?: text(R.string.not_available)) {
            Graph(cpu, text(R.string.cpu_clock))
        }
    })
    Pair({
        Card(text(R.string.battery), "${battery.percent}%") {
            Level(battery.percent / 100f, text(R.string.battery), color = if (battery.percent <= 15) Palette.danger else accentColor)
            Fact(text(R.string.temperature), String.format(Locale.getDefault(), "%.1f °C", battery.celsius))
            Fact(text(R.string.status), text(if (battery.charging) R.string.charging else R.string.on_battery))
        }
    }, {
        Card(text(R.string.system), null) {
            Fact(text(R.string.uptime), duration(l.uptimeMs))
            Fact(text(R.string.android_version), "${android.os.Build.VERSION.RELEASE} (API ${android.os.Build.VERSION.SDK_INT})")
            Fact(text(R.string.device), "${android.os.Build.MANUFACTURER} ${android.os.Build.MODEL}")
            Fact(text(R.string.own_cpu_time), "${l.appCpuMs / 1000} s")
        }
    })
    if (l.cores.isNotEmpty()) {
        Card(text(R.string.cores), null) {
            l.cores.forEachIndexed { i, c ->
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("${i + 1}", style = Type.small, color = Palette.muted)
                    Level(c.currentKhz.toFloat() / c.maxKhz, "$i", Modifier.weight(1f))
                    Text(String.format(Locale.getDefault(), "%.2f / %.2f GHz", c.currentKhz / 1e6, c.maxKhz / 1e6), style = Type.small)
                }
            }
        }
    }
}

private fun cpuLevel(l: Load): Float? = l.cpu ?: l.cores.takeIf { it.isNotEmpty() }?.let { cores ->
    (cores.sumOf { it.currentKhz }.toDouble() / cores.sumOf { it.maxKhz }).toFloat()
}

private fun MutableList<Float>.push(v: Float) {
    add(v)
    if (size > HISTORY) removeAt(0)
}

private fun duration(ms: Long): String {
    val m = ms / 60_000
    return "%d:%02d".format(m / 60, m % 60)
}

@Composable
private fun Storage() {
    val container = LocalContainer.current
    val desktop = container.desktop
    val places by container.files.places.collectAsStateWithLifecycle()
    val index by container.index.state.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { container.index.prepare() }
    val stats by produceState<StorageStats?>(null, index) {
        if (index is FileIndex.State.Ready) value = runCatching { container.engine.storageStats(15) }.getOrNull()
    }
    places.filter { it.totalBytes > 0 }.forEach { p ->
        Card(p.name, "${bytes(p.totalBytes - p.freeBytes)} / ${bytes(p.totalBytes)}") { Level(1 - p.freeBytes.toFloat() / p.totalBytes, p.name) }
    }
    if (!container.files.hasFullAccess) {
        Text(text(R.string.need_access_detail), color = Palette.muted)
        return
    }
    when (val i = index) {
        is FileIndex.State.Building -> Text(text(R.string.indexing, i.items), color = Palette.muted)
        FileIndex.State.Missing -> NxButton(text(R.string.analyse)) { container.index.prepare(force = true) }
        is FileIndex.State.Ready -> Unit
    }
    val s = stats ?: return
    Card(text(R.string.by_kind), text(R.string.item_count, s.files.toInt())) {
        val max = s.byKind.maxOfOrNull { it.bytes }?.coerceAtLeast(1) ?: 1
        s.byKind.forEach { k ->
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Glyph(kindIcon(k.kind), size = 16.dp, tint = Palette.muted)
                Text(text(kindLabel(k.kind)), Modifier.weight(0.7f), maxLines = 1)
                Level(k.bytes.toFloat() / max, k.kind.name, Modifier.weight(1f))
                Text(bytes(k.bytes), Modifier.weight(0.5f), style = Type.small, textAlign = androidx.compose.ui.text.style.TextAlign.End)
            }
        }
    }
    Section(text(R.string.largest_files)) {
        s.largest.forEach { f ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .clip(ControlShape)
                    .clickable { desktop.open(dev.nexus.desktop.desktop.InternalApp.FILES, f.path.substringBeforeLast('/')) }
                    .padding(vertical = 7.dp, horizontal = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Glyph(kindIcon(f.kind), tint = Palette.muted)
                Column(Modifier.weight(1f)) {
                    Text(f.name, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                    Text(f.path.substringBeforeLast('/'), style = Type.small, color = Palette.muted, maxLines = 1, overflow = TextOverflow.StartEllipsis)
                }
                Text(bytes(f.size), style = Type.small)
            }
        }
    }
}

fun kindLabel(k: FileKind) = when (k) {
    FileKind.FOLDER -> R.string.kind_folder
    FileKind.IMAGE -> R.string.kind_image
    FileKind.VIDEO -> R.string.kind_video
    FileKind.AUDIO -> R.string.kind_audio
    FileKind.DOCUMENT -> R.string.kind_document
    FileKind.ARCHIVE -> R.string.kind_archive
    FileKind.APP -> R.string.kind_app
    FileKind.CODE -> R.string.kind_code
    FileKind.OTHER -> R.string.kind_other
}

/** Two cards side by side, or stacked in a narrow window. */
@Composable
private fun Pair(first: @Composable () -> Unit, second: @Composable () -> Unit) = BoxWithConstraints {
    if (maxWidth < 520.dp) {
        Column(verticalArrangement = Arrangement.spacedBy(14.dp)) { first(); second() }
    } else {
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Box(Modifier.weight(1f)) { first() }
            Box(Modifier.weight(1f)) { second() }
        }
    }
}

@Composable
private fun Card(title: String, value: String?, content: @Composable ColumnScope.() -> Unit) = Column(
    Modifier.fillMaxWidth().clip(PanelShape).background(Palette.raised.copy(alpha = 0.6f)).padding(14.dp),
    verticalArrangement = Arrangement.spacedBy(10.dp),
) {
    Row {
        Text(title, Modifier.weight(1f), style = Type.strong)
        if (value != null) Text(value, color = Palette.muted)
    }
    content()
}

@Composable
private fun Fact(label: String, value: String) = Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
    Text(label, Modifier.weight(1f), style = Type.small, color = Palette.muted)
    Text(value, style = Type.small)
}

@Composable
private fun Graph(values: List<Float>, label: String) {
    val accent = accentColor
    Box(
        Modifier.fillMaxWidth().height(72.dp).semantics { contentDescription = label }.drawBehind {
            for (i in 1..3) drawLine(Palette.line, Offset(0f, size.height * i / 4), Offset(size.width, size.height * i / 4))
            if (values.size < 2) return@drawBehind
            val step = size.width / (HISTORY - 1)
            // New readings enter on the right.
            val start = size.width - step * (values.size - 1)
            val line = Path()
            values.forEachIndexed { i, v ->
                val p = Offset(start + step * i, size.height * (1 - v.coerceIn(0f, 1f)))
                if (i == 0) line.moveTo(p.x, p.y) else line.lineTo(p.x, p.y)
            }
            val area = Path().apply { addPath(line); lineTo(size.width, size.height); lineTo(start, size.height); close() }
            drawPath(area, accent.copy(alpha = 0.13f))
            drawPath(line, accent, style = Stroke(1.5.dp.toPx()))
        },
    )
}
