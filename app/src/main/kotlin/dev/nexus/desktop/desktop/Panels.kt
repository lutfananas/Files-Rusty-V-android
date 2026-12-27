package dev.nexus.desktop.desktop

import android.content.Intent
import android.net.Uri
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.nexus.desktop.R
import dev.nexus.desktop.data.FileIndex
import dev.nexus.desktop.data.NetworkKind
import dev.nexus.desktop.data.NotificationListener
import dev.nexus.desktop.data.Orientation
import dev.nexus.desktop.data.Settings
import dev.nexus.desktop.ui.ControlShape
import dev.nexus.desktop.ui.EmptyState
import dev.nexus.desktop.ui.Glyph
import dev.nexus.desktop.ui.IconAction
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.Level
import dev.nexus.desktop.ui.MenuItem
import dev.nexus.desktop.ui.NxButton
import dev.nexus.desktop.ui.NxTextField
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.PanelShape
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.accentColor
import dev.nexus.desktop.ui.glass
import dev.nexus.desktop.ui.hoverTint
import dev.nexus.desktop.ui.itemInput
import dev.nexus.engine.FileEntry
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import android.provider.Settings as AndroidSettings
import java.time.DayOfWeek
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.time.temporal.WeekFields
import java.util.Locale

@Composable
fun BoxScope.Panels(desktop: Desktop, settings: Settings, panel: Panel?, compact: Boolean) {
    // Panels come out of the dock, next to the button that opens them.
    val side = if (compact) Modifier.padding(bottom = DOCK_COMPACT) else Modifier.padding(start = DOCK)

    @Composable
    fun slot(which: Panel, align: Alignment, modifier: Modifier, content: @Composable () -> Unit) = AnimatedVisibility(
        panel == which,
        Modifier.align(align).then(modifier),
        enter = fadeIn(tween(140)) + scaleIn(tween(200), 0.94f, TransformOrigin(0f, if (compact) 1f else 0f)),
        exit = fadeOut(tween(100)) + scaleOut(tween(120), 0.96f, TransformOrigin(0f, if (compact) 1f else 0f)),
    ) { content() }
    val corner = if (compact) Alignment.BottomCenter else Alignment.TopStart
    slot(Panel.START, Alignment.Center, side) { Launcher(desktop, settings) }
    slot(Panel.CONTROL, corner, side.padding(10.dp)) { ControlPanel(desktop, settings) }
    slot(Panel.CALENDAR, corner, side.padding(10.dp)) { CalendarPanel(desktop) }
    slot(Panel.SWITCHER, Alignment.Center, Modifier) { Switcher(desktop) }
}

@Composable
private fun PanelCard(tag: String, width: Int, content: @Composable ColumnScope.() -> Unit) = Column(
    Modifier
        .widthIn(max = width.dp)
        .fillMaxWidth()
        .testTag(tag)
        .glass(PanelShape, opacity = 0.86f)
        .border(1.dp, Palette.line, PanelShape)
        // Clicks on the card itself must not reach the layer that closes it.
        .pointerInput(Unit) { detectTapGestures { } }
        .padding(16.dp),
    verticalArrangement = Arrangement.spacedBy(12.dp),
    content = content,
)

// region Launcher

/** All apps on one page over the whole workspace, with the search field first. */
@Composable
private fun Launcher(desktop: Desktop, settings: Settings) {
    val container = LocalContainer.current
    var query by remember { mutableStateOf("") }
    val apps by container.apps.apps.collectAsStateWithLifecycle()
    val index by container.index.state.collectAsStateWithLifecycle()
    val internal = InternalApp.entries.filter { it.listed }
    val internalNames = internal.map { text(it.label) }

    val matches by produceState(emptyList<String>(), query, apps) {
        value = if (query.isBlank()) emptyList() else {
            val names = internalNames + apps.map { it.label }
            val keys = internal.map { it.key } + apps.map { it.key }
            container.engine.rank(query, names).map { keys[it] }.take(12)
        }
    }
    val files by produceState(emptyList<FileEntry>(), query, index) {
        if (query.length < 2) {
            value = emptyList()
            return@produceState
        }
        container.index.prepare()
        // Waits for a pause in typing.
        delay(120)
        value = if (index is FileIndex.State.Ready) runCatching { container.engine.search(query, limit = 12) }.getOrDefault(emptyList()) else emptyList()
    }

    Box(
        Modifier.fillMaxSize().testTag("start").glass(RectangleShape, Palette.ink, 0.42f).pointerInput(Unit) { detectTapGestures { desktop.dismissOverlays() } },
        contentAlignment = Alignment.TopCenter,
    ) {
        Column(
            Modifier.widthIn(max = 1080.dp).fillMaxSize().imePadding().padding(start = 20.dp, end = 20.dp, top = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            NxTextField(query, { query = it }, Modifier.widthIn(max = 480.dp).fillMaxWidth(), text(R.string.search_all), Icons.MagnifyingGlass, autoFocus = true) {
                matches.firstOrNull()?.let(desktop::launch) ?: files.firstOrNull()?.let(desktop::openFile)
            }
            if (query.isNotBlank()) {
                Column(Modifier.widthIn(max = 640.dp)) { SearchResults(desktop, matches, files, index) }
            } else {
                LazyVerticalGrid(GridCells.Adaptive(118.dp), Modifier.weight(1f), contentPadding = PaddingValues(bottom = 24.dp)) {
                    fun group(title: Int, prefix: String, keys: List<String>) {
                        if (keys.isEmpty()) return
                        item(prefix, span = { GridItemSpan(maxLineSpan) }) { GroupTitle(text(title)) }
                        items(keys, key = { "$prefix$it" }) { AppTile(desktop, settings, it, icon = 72.dp) }
                    }
                    group(R.string.favorites, "f-", settings.favorites.toList())
                    group(R.string.all_apps, "a-", internal.map { it.key } + apps.map { it.key })
                }
            }
        }
    }
}

@Composable
private fun GroupTitle(label: String) =
    Text(label, Modifier.padding(top = 8.dp, bottom = 6.dp, start = 6.dp), style = Type.strong, color = Palette.text.copy(alpha = 0.75f))

@Composable
private fun ColumnScope.SearchResults(desktop: Desktop, apps: List<String>, files: List<FileEntry>, index: FileIndex.State) {
    if (apps.isEmpty() && files.isEmpty() && index !is FileIndex.State.Building) {
        Box(Modifier.weight(1f)) { EmptyState(Icons.MagnifyingGlass, text(R.string.nothing_found)) }
        return
    }
    LazyColumn(Modifier.weight(1f)) {
        if (apps.isNotEmpty()) item { GroupTitle(text(R.string.apps)) }
        items(apps, key = { it }) { k -> ResultRow(targetLabel(k), null, { TargetIcon(k, 28.dp) }) { desktop.launch(k) } }
        if (files.isNotEmpty() || index is FileIndex.State.Building) item { GroupTitle(text(R.string.files)) }
        if (index is FileIndex.State.Building) item { Text(text(R.string.indexing, index.items), Modifier.padding(8.dp), color = Palette.muted) }
        items(files, key = { it.path }) { f ->
            ResultRow(f.name, f.path.substringBeforeLast('/'), { Glyph(kindIcon(f.kind), size = 22.dp, tint = accentColor) }) { desktop.openFile(f) }
        }
    }
}

@Composable
private fun ResultRow(title: String, detail: String?, icon: @Composable () -> Unit, onClick: () -> Unit) = Row(
    Modifier.fillMaxWidth().clip(ControlShape).clickable(onClick = onClick).padding(8.dp),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(12.dp),
) {
    Box(Modifier.size(28.dp), contentAlignment = Alignment.Center) { icon() }
    Column {
        Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (detail != null) Text(detail, style = Type.small, color = Palette.muted, maxLines = 1, overflow = TextOverflow.StartEllipsis)
    }
}

/** App in a grid with the full app menu; used by the start menu and the application centre. */
@Composable
fun AppTile(desktop: Desktop, settings: Settings, target: String, modifier: Modifier = Modifier, icon: Dp = 56.dp) {
    val label = targetLabel(target)
    val anchor = rememberAnchor()
    val menu = appMenu(desktop, settings, target)
    Column(
        modifier
            .fillMaxWidth()
            .clip(ControlShape)
            .anchor(anchor)
            .semantics { contentDescription = label }
            .hoverTint()
            .itemInput(target, onClick = { desktop.launch(target) }, onOpen = {}, onMenu = { desktop.showMenu(menu, anchor.toRoot(it)) })
            .padding(horizontal = 4.dp, vertical = 10.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        TargetIcon(target, icon)
        Text(label, style = Type.small, maxLines = 2, minLines = 2, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
    }
}

@Composable
fun appMenu(desktop: Desktop, settings: Settings, target: String): List<MenuItem?> {
    val container = LocalContainer.current
    val pinned = target in settings.pinned
    val favorite = target in settings.favorites
    val external = InternalApp.ofKey(target) == null
    return buildList {
        add(MenuItem(text(R.string.open), Icons.ArrowSquareOut) { desktop.launch(target) })
        if (external) add(MenuItem(text(R.string.open_split), Icons.Columns) { desktop.launchSplit(target) })
        add(null)
        add(MenuItem(text(if (pinned) R.string.unpin else R.string.pin), if (pinned) Icons.PushPinSlash else Icons.PushPin) { desktop.togglePin(target) })
        add(MenuItem(text(R.string.add_to_desktop), Icons.Desktop) { desktop.addToDesktop(target) })
        add(MenuItem(text(if (favorite) R.string.remove_favorite else R.string.add_favorite), if (favorite) Icons.StarFill else Icons.Star) { desktop.toggleFavorite(target) })
        if (external) {
            val uri = container.apps.find(target)?.let { Uri.fromParts("package", it.packageName, null) } ?: return@buildList
            add(null)
            add(MenuItem(text(R.string.app_info), Icons.Info) { desktop.start(Intent(AndroidSettings.ACTION_APPLICATION_DETAILS_SETTINGS, uri)) })
            add(MenuItem(text(R.string.uninstall), Icons.Trash, danger = true) { desktop.start(Intent(Intent.ACTION_DELETE, uri)) })
        }
    }
}

// endregion
// region Quick settings

@Composable
private fun ControlPanel(desktop: Desktop, settings: Settings) {
    val container = LocalContainer.current
    val system = container.system
    val scope = rememberCoroutineScope()
    val network by system.network.collectAsStateWithLifecycle()
    val battery by system.battery.collectAsStateWithLifecycle()
    val volume by system.volume.collectAsStateWithLifecycle()
    val brightness by system.brightness.collectAsStateWithLifecycle()
    val bluetooth by system.bluetooth.collectAsStateWithLifecycle()
    val torch by system.torch.collectAsStateWithLifecycle()
    val tasks by container.tasks.running.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val writeSettings = Intent(AndroidSettings.ACTION_MANAGE_WRITE_SETTINGS, Uri.fromParts("package", context.packageName, null))

    PanelCard("control", 340) {
        tasks.forEach { t ->
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(t.title, style = Type.strong)
                        Text(t.progress.current, style = Type.small, color = Palette.muted, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                    }
                    IconAction(Icons.X, text(android.R.string.cancel)) { container.tasks.cancel(t.id) }
                }
                Level(t.progress.fraction ?: 0f, t.title)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Tile(Icons.WifiHigh, text(R.string.wifi), network == NetworkKind.WIFI) {
                if (settings.rootMode) scope.launch { container.root.setWifi(network != NetworkKind.WIFI) }
                else desktop.start(Intent(AndroidSettings.Panel.ACTION_WIFI))
            }
            Tile(Icons.Bluetooth, text(R.string.bluetooth), bluetooth) {
                if (settings.rootMode) scope.launch { container.root.setBluetooth(!bluetooth) }
                else desktop.start(Intent(AndroidSettings.ACTION_BLUETOOTH_SETTINGS))
            }
            if (system.hasTorch) Tile(Icons.Flashlight, text(R.string.torch), torch) { system.setTorch(!torch) }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            val landscape = settings.orientation == Orientation.LANDSCAPE
            Tile(Icons.DeviceRotate, text(R.string.landscape), landscape) {
                container.settings.update { it.copy(orientation = if (landscape) Orientation.AUTO else Orientation.LANDSCAPE) }
            }
            Tile(Icons.Laptop, text(R.string.app_connect), false) { desktop.open(InternalApp.CONNECT) }
            Tile(Icons.Gear, text(R.string.app_settings), false) { desktop.open(InternalApp.SETTINGS) }
        }
        SliderRow(if (volume == 0f) Icons.SpeakerSlash else Icons.SpeakerHigh, text(R.string.volume), volume, system::setVolume)
        if (system.canSetBrightness) {
            SliderRow(Icons.Sun, text(R.string.brightness), brightness, system::setBrightness)
        } else {
            NxButton(text(R.string.allow_brightness), icon = Icons.Sun) { desktop.start(writeSettings) }
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Glyph(if (battery.charging) Icons.BatteryCharging else Icons.BatteryHigh, tint = Palette.muted)
            Text(
                text(if (battery.charging) R.string.battery_charging else R.string.battery_level, battery.percent, battery.celsius),
                Modifier.weight(1f),
                style = Type.small,
                color = Palette.muted,
            )
            IconAction(Icons.SlidersHorizontal, text(R.string.android_settings)) { desktop.start(Intent(AndroidSettings.ACTION_SETTINGS)) }
        }
    }
}

@Composable
private fun RowScope.Tile(icon: ImageVector, label: String, on: Boolean, onClick: () -> Unit) = Column(
    Modifier
        .weight(1f)
        .clip(ControlShape)
        .background(if (on) accentColor else Palette.raised)
        .clickable(onClick = onClick)
        .padding(horizontal = 10.dp, vertical = 11.dp),
    verticalArrangement = Arrangement.spacedBy(8.dp),
) {
    val ink = if (on) Palette.ink else Palette.text
    Glyph(icon, tint = ink)
    Text(label, style = Type.small, color = ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

@Composable
private fun SliderRow(icon: ImageVector, label: String, value: Float, onChange: (Float) -> Unit) =
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Glyph(icon)
        Level(value, label, Modifier.weight(1f), onChange = onChange)
    }

// endregion
// region Notifications and calendar

@Composable
private fun CalendarPanel(desktop: Desktop) {
    val context = LocalContext.current
    val container = LocalContainer.current
    val entries by NotificationListener.active.collectAsStateWithLifecycle()
    val resumes by desktop.resumes.collectAsStateWithLifecycle()
    val allowed = remember(resumes) { NotificationListener.allowed(context) }
    val apps by container.apps.apps.collectAsStateWithLifecycle()

    PanelCard("calendar", 340) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(text(R.string.notifications), Modifier.weight(1f), style = Type.title)
            if (entries.any { it.clearable }) NxButton(text(R.string.clear_all)) { NotificationListener.dismissAll() }
        }
        when {
            !allowed -> {
                Text(text(R.string.notifications_off), style = Type.small, color = Palette.muted)
                NxButton(text(R.string.allow), primary = true) { desktop.start(Intent(AndroidSettings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) }
            }
            entries.isEmpty() -> Text(text(R.string.no_notifications), color = Palette.muted)
            else -> LazyColumn(Modifier.heightIn(max = 260.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                items(entries, key = { it.key }) { n ->
                    val app = remember(apps, n.packageName) { apps.find { it.packageName == n.packageName } }
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .clip(ControlShape)
                            .background(Palette.raised.copy(alpha = 0.7f))
                            .clickable(enabled = n.intent != null) { n.intent?.let(desktop::send) }
                            .padding(start = 10.dp, top = 8.dp, bottom = 8.dp),
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        if (app != null) TargetIcon(app.key, 24.dp) else Glyph(Icons.Bell)
                        Column(Modifier.weight(1f)) {
                            Text(n.title, style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(n.text, style = Type.small, color = Palette.muted, maxLines = 3, overflow = TextOverflow.Ellipsis)
                        }
                        if (n.clearable) IconAction(Icons.X, text(R.string.dismiss), size = 30.dp) { NotificationListener.dismiss(n.key) }
                    }
                }
            }
        }
        Box(Modifier.fillMaxWidth().size(1.dp).background(Palette.line))
        MonthGrid()
    }
}

@Composable
private fun MonthGrid() {
    val today = rememberNow().date
    var month by remember { mutableStateOf(YearMonth.from(today)) }
    val locale = Locale.getDefault()
    val first = WeekFields.of(locale).firstDayOfWeek
    val days = (0L..6L).map { first.plus(it) }
    val offset = (month.atDay(1).dayOfWeek.value - first.value + 7) % 7
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(month.format(DateTimeFormatter.ofPattern("LLLL yyyy", locale)).replaceFirstChar { it.titlecase(locale) }, Modifier.weight(1f), style = Type.strong)
        IconAction(Icons.CaretLeft, text(R.string.previous_month)) { month = month.minusMonths(1) }
        IconAction(Icons.CaretRight, text(R.string.next_month)) { month = month.plusMonths(1) }
    }
    Column {
        Row {
            days.forEach { d: DayOfWeek ->
                Text(d.getDisplayName(TextStyle.NARROW, locale), Modifier.weight(1f).padding(vertical = 4.dp), style = Type.small, color = Palette.muted, textAlign = TextAlign.Center)
            }
        }
        (0 until (offset + month.lengthOfMonth() + 6) / 7).forEach { week ->
            Row {
                (0..6).forEach { i ->
                    val day = week * 7 + i - offset + 1
                    val valid = day in 1..month.lengthOfMonth()
                    val isToday = valid && month.atDay(day) == today
                    Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                        Box(Modifier.size(30.dp).clip(ControlShape).background(if (isToday) accentColor else Color.Transparent), contentAlignment = Alignment.Center) {
                            if (valid) Text("$day", style = Type.small, color = if (isToday) Palette.ink else Palette.text)
                        }
                    }
                }
            }
        }
    }
}

// endregion

@Composable
private fun Switcher(desktop: Desktop) {
    val wm by desktop.windows.collectAsStateWithLifecycle()
    Column(
        Modifier.width(380.dp).glass(PanelShape, opacity = 0.9f).border(1.dp, Palette.line, PanelShape).padding(8.dp).verticalScroll(rememberScrollState()),
    ) {
        wm.windows.reversed().forEach { w ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .clip(ControlShape)
                    .background(if (w.id == wm.focused?.id) accentColor.copy(alpha = 0.16f) else Color.Transparent)
                    .clickable { desktop.focus(w.id); desktop.dismissOverlays() }
                    .padding(10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                TargetIcon(w.key, 28.dp)
                Text(w.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}
