package dev.nexus.desktop.apps

import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.Settings as AndroidSettings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.nexus.desktop.R
import dev.nexus.desktop.data.DesktopItem
import dev.nexus.desktop.data.Place
import dev.nexus.desktop.data.Settings
import dev.nexus.desktop.data.isDocument
import dev.nexus.desktop.desktop.Desktop
import dev.nexus.desktop.desktop.LocalContainer
import dev.nexus.desktop.desktop.anchor
import dev.nexus.desktop.desktop.bytes
import dev.nexus.desktop.desktop.dateTime
import dev.nexus.desktop.desktop.fileDrop
import dev.nexus.desktop.desktop.kindIcon
import dev.nexus.desktop.desktop.rememberAnchor
import dev.nexus.desktop.desktop.startFileDrag
import dev.nexus.desktop.desktop.text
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
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.accentColor
import dev.nexus.desktop.ui.backgroundMenu
import dev.nexus.desktop.ui.hoverTint
import dev.nexus.desktop.ui.itemInput
import dev.nexus.engine.FileEntry
import dev.nexus.engine.FileKind
import dev.nexus.engine.SortKey
import kotlinx.coroutines.launch

@Composable
fun Files(windowId: Int, start: String?) {
    val container = LocalContainer.current
    val desktop = container.desktop
    val vm = viewModel { FilesViewModel(container, start) }
    val state by vm.state.collectAsStateWithLifecycle()
    val settings by container.settings.state.collectAsStateWithLifecycle()
    val s = settings ?: return
    var filterRequest by remember { mutableIntStateOf(0) }
    var preview by remember { mutableStateOf(false) }

    val path = state.tab.path
    val home = text(R.string.internal_storage)
    LaunchedEffect(path) { desktop.setContent(windowId, if (path == container.files.home) home else container.files.nameOf(path), path) }
    DisposableEffect(windowId) {
        desktop.setKeyHandler(windowId) { e -> vm.onKey(e) { filterRequest++ } }
        onDispose { desktop.setKeyHandler(windowId, null) }
    }

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth >= 640.dp
        val room = maxWidth >= 860.dp
        val single = state.tab.selected.singleOrNull()
        Row {
            if (wide) Sidebar(vm, path)
            Column(Modifier.weight(1f)) {
                Toolbar(vm, state, s, wide, filterRequest, preview, canPreview = room) { preview = !preview }
                Row(Modifier.weight(1f)) {
                    state.panes.forEachIndexed { i, pane ->
                        if (i > 0) Box(Modifier.width(1.dp).fillMaxHeight().background(Palette.line))
                        PaneView(vm, desktop, pane, i, i == state.active, state.panes.size > 1, s, wide, Modifier.weight(1f))
                    }
                }
                StatusBar(state.tab)
            }
            if (preview && room && single != null) {
                Box(Modifier.width(1.dp).fillMaxHeight().background(Palette.line))
                Details(single, Modifier.width(260.dp))
            }
        }
    }
}

// region Sidebar

@Composable
private fun Sidebar(vm: FilesViewModel, current: String) {
    val files = LocalContainer.current.files
    val places by files.places.collectAsStateWithLifecycle()
    val grant = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { r ->
        r.data?.data?.let(files::keepAccess)
    }
    val folders = listOf(
        Triple(R.string.folder_download, Environment.DIRECTORY_DOWNLOADS, Icons.FolderPlus),
        Triple(R.string.folder_documents, Environment.DIRECTORY_DOCUMENTS, Icons.FileText),
        Triple(R.string.folder_pictures, Environment.DIRECTORY_PICTURES, Icons.Image),
        Triple(R.string.folder_camera, Environment.DIRECTORY_DCIM, Icons.Image),
        Triple(R.string.folder_videos, Environment.DIRECTORY_MOVIES, Icons.FilmStrip),
        Triple(R.string.folder_music, Environment.DIRECTORY_MUSIC, Icons.MusicNote),
    )
    Column(
        Modifier.width(184.dp).fillMaxHeight().background(Palette.ink.copy(alpha = 0.35f)).verticalScroll(rememberScrollState()).padding(8.dp),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        SideRow(Icons.House, text(R.string.home), current == files.home, Modifier.fileDrop { vm.drop(it, files.home) }) { vm.go(files.home) }
        folders.forEach { (label, dir, icon) ->
            val path = "${files.home}/$dir"
            SideRow(icon, text(label), current == path, Modifier.fileDrop { vm.drop(it, path) }) { vm.go(path) }
        }
        Text(text(R.string.drives), Modifier.padding(start = 8.dp, top = 14.dp, bottom = 4.dp), style = Type.small, color = Palette.muted)
        places.forEach { p -> Drive(vm, p, current == p.path) { p.grant?.let(grant::launch) } }
    }
}

@Composable
private fun SideRow(icon: ImageVector, label: String, active: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) = Row(
    modifier
        .fillMaxWidth()
        .height(34.dp)
        .clip(ControlShape)
        .background(if (active) accentColor.copy(alpha = 0.14f) else Color.Transparent)
        .clickable(onClick = onClick)
        .padding(horizontal = 9.dp),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(10.dp),
) {
    Glyph(icon, size = 16.dp, tint = if (active) accentColor else Palette.muted)
    Text(label, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

@Composable
private fun Drive(vm: FilesViewModel, p: Place, active: Boolean, onGrant: () -> Unit) {
    val path = p.path
    Column(Modifier.fileDrop(path != null) { vm.drop(it, path!!) }) {
        SideRow(if (p.removable) Icons.Usb else Icons.HardDrive, p.name, active) { if (path != null) vm.go(path) else onGrant() }
        if (path == null) {
            Text(text(R.string.tap_to_allow), Modifier.padding(start = 35.dp), style = Type.small, color = Palette.muted)
        } else if (p.totalBytes > 0) {
            Column(Modifier.padding(start = 35.dp, end = 9.dp, bottom = 6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Level(1 - p.freeBytes.toFloat() / p.totalBytes, p.name)
                Text(text(R.string.free_space, bytes(p.freeBytes)), style = Type.small, color = Palette.muted)
            }
        }
    }
}

// endregion
// region Toolbar and tabs

@Composable
private fun Toolbar(
    vm: FilesViewModel,
    state: FilesState,
    settings: Settings,
    wide: Boolean,
    filterRequest: Int,
    preview: Boolean,
    canPreview: Boolean,
    onPreview: () -> Unit,
) {
    val container = LocalContainer.current
    val desktop = container.desktop
    val tab = state.tab
    val clip by desktop.clip.collectAsStateWithLifecycle()
    val anchor = rememberAnchor()
    var filtering by remember(tab.id, tab.path) { mutableStateOf(tab.filter.isNotEmpty()) }
    LaunchedEffect(filterRequest) { if (filterRequest > 0) filtering = true }

    val sorts = listOf(
        SortKey.NAME to R.string.sort_name,
        SortKey.SIZE to R.string.sort_size,
        SortKey.MODIFIED to R.string.sort_modified,
        SortKey.KIND to R.string.sort_kind,
    )
    val menu = sorts.map { (k, label) ->
        MenuItem(text(label), if (settings.sort == k) (if (settings.sortDescending) Icons.SortDescending else Icons.SortAscending) else null) { vm.sortBy(k) }
    } + listOf(
        null,
        MenuItem(text(if (settings.filesAsGrid) R.string.view_list else R.string.view_grid), if (settings.filesAsGrid) Icons.List else Icons.GridFour) {
            container.settings.update { it.copy(filesAsGrid = !it.filesAsGrid) }
        },
        MenuItem(text(if (settings.showHidden) R.string.hide_hidden else R.string.show_hidden), if (settings.showHidden) Icons.EyeSlash else Icons.Eye) {
            container.settings.update { it.copy(showHidden = !it.showHidden) }
        },
        MenuItem(text(if (state.panes.size > 1) R.string.close_split else R.string.split_view), Icons.Columns, enabled = wide || state.panes.size > 1) { vm.toggleSplit() },
        MenuItem(text(R.string.new_tab), Icons.Plus, "Ctrl+T") { vm.newTab() },
    )

    Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 5.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        IconAction(Icons.ArrowLeft, text(R.string.back), enabled = tab.back.isNotEmpty()) { vm.back() }
        if (wide) IconAction(Icons.ArrowRight, text(R.string.forward), enabled = tab.forward.isNotEmpty()) { vm.forward() }
        IconAction(Icons.ArrowUp, text(R.string.up), enabled = container.files.parentOf(tab.path) != null) { vm.up() }
        if (filtering) {
            NxTextField(tab.filter, vm::filter, Modifier.weight(1f).padding(horizontal = 4.dp), text(R.string.filter_hint), Icons.MagnifyingGlass, autoFocus = true)
            IconAction(Icons.X, text(R.string.close)) { vm.filter(""); filtering = false }
        } else {
            Breadcrumbs(vm, tab.path, Modifier.weight(1f))
            IconAction(Icons.MagnifyingGlass, text(R.string.filter_hint)) { filtering = true }
        }
        if (clip != null) IconAction(Icons.Clipboard, text(R.string.paste), active = true) { vm.paste() }
        IconAction(Icons.FolderPlus, text(R.string.new_folder)) { vm.newFolder() }
        if (canPreview) IconAction(Icons.Info, text(R.string.details), active = preview, onClick = onPreview)
        IconAction(Icons.SlidersHorizontal, text(R.string.view_options), Modifier.anchor(anchor)) { desktop.showMenu(menu, anchor.toRoot(Offset(0f, 110f))) }
    }
}

@Composable
private fun Breadcrumbs(vm: FilesViewModel, path: String, modifier: Modifier) {
    val files = LocalContainer.current.files
    val places by files.places.collectAsStateWithLifecycle()
    val crumbs = remember(path, places) { files.breadcrumbs(path) }
    val scroll = rememberScrollState()
    LaunchedEffect(path, scroll.maxValue) { scroll.scrollTo(scroll.maxValue) }
    Row(modifier.horizontalScroll(scroll), verticalAlignment = Alignment.CenterVertically) {
        crumbs.forEachIndexed { i, (name, target) ->
            if (i > 0) Glyph(Icons.CaretRight, size = 12.dp, tint = Palette.muted)
            val last = i == crumbs.lastIndex
            Text(
                name,
                Modifier.clip(ControlShape).fileDrop(!last) { vm.drop(it, target) }.clickable { vm.go(target) }.padding(horizontal = 7.dp, vertical = 7.dp),
                style = if (last) Type.strong else Type.body,
                color = if (last) Palette.text else Palette.muted,
                maxLines = 1,
            )
        }
    }
}

@Composable
private fun Tabs(vm: FilesViewModel, pane: Pane, index: Int, split: Boolean) {
    val files = LocalContainer.current.files
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 6.dp), horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        pane.tabs.forEach { t ->
            val active = t.id == pane.activeId
            Row(
                Modifier
                    .height(32.dp)
                    .widthIn(max = 190.dp)
                    .clip(ControlShape)
                    .fileDrop(!active) { vm.drop(it, t.path) }
                    .background(if (active) Palette.raised else Color.Transparent)
                    .clickable { vm.selectTab(index, t.id) }
                    .padding(start = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    if (t.path == files.home) text(R.string.home) else files.nameOf(t.path),
                    Modifier.weight(1f, fill = false),
                    style = Type.small,
                    color = if (active) Palette.text else Palette.muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (pane.tabs.size > 1 || split) IconAction(Icons.X, text(R.string.close_tab), size = 28.dp) { vm.closeTab(index, t.id) }
            }
        }
        IconAction(Icons.Plus, text(R.string.new_tab), size = 32.dp) { vm.activate(index); vm.newTab() }
    }
}

// endregion
// region File list

@Composable
private fun PaneView(
    vm: FilesViewModel,
    desktop: Desktop,
    pane: Pane,
    index: Int,
    active: Boolean,
    split: Boolean,
    settings: Settings,
    wide: Boolean,
    modifier: Modifier,
) {
    val tab = pane.tab
    val anchor = rememberAnchor()
    val clip by desktop.clip.collectAsStateWithLifecycle()
    val menu = listOf(
        MenuItem(text(R.string.new_folder), Icons.FolderPlus, "Ctrl+N") { vm.newFolder() },
        MenuItem(text(R.string.new_file), Icons.FileText) { vm.newFile() },
        null,
        MenuItem(text(R.string.paste), Icons.Clipboard, "Ctrl+V", enabled = clip != null) { vm.paste() },
        MenuItem(text(R.string.select_all), Icons.Check, "Ctrl+A") { vm.selectAll() },
    )
    Column(
        modifier
            .fillMaxHeight()
            .testTag("pane-$index")
            .pointerInput(index) {
                // Any press makes this the active pane before the pressed item acts on it.
                awaitPointerEventScope { while (true) if (awaitPointerEvent(PointerEventPass.Initial).changes.any { it.pressed && !it.previousPressed }) vm.activate(index) }
            },
    ) {
        if (pane.tabs.size > 1 || split) Tabs(vm, pane, index, split)
        Box(Modifier.weight(1f).fillMaxWidth().fileDrop { vm.activate(index); vm.drop(it, tab.path) }.anchor(anchor).then(if (split && !active) Modifier.alpha(0.72f) else Modifier)) {
            Box(Modifier.fillMaxSize().backgroundMenu(onClick = vm::clearSelection) { desktop.showMenu(menu, anchor.toRoot(it)) })
            val entries = tab.entries
            when {
                tab.denied -> NeedAccess(desktop)
                tab.error != null -> EmptyState(Icons.Warning, tab.error)
                entries == null -> Unit
                entries.isEmpty() -> EmptyState(Icons.Folder, text(if (tab.filter.isEmpty()) R.string.folder_empty else R.string.nothing_found))
                else -> Entries(vm, desktop, tab, entries, settings, wide)
            }
        }
    }
}

@Composable
private fun NeedAccess(desktop: Desktop) {
    val context = LocalContext.current
    val container = LocalContainer.current
    val scope = rememberCoroutineScope()
    EmptyState(Icons.ShieldCheck, text(R.string.need_access), text(R.string.need_access_detail)) {
        NxButton(text(R.string.allow), primary = true) {
            scope.launch {
                if (container.settings.current.rootMode && container.root.grantPermissions()) {
                    desktop.resumes.value++
                } else {
                    desktop.start(Intent(AndroidSettings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.fromParts("package", context.packageName, null)))
                }
            }
        }
    }
}

@Composable
private fun Entries(vm: FilesViewModel, desktop: Desktop, tab: Tab, entries: List<FileEntry>, settings: Settings, wide: Boolean) {
    val clip by desktop.clip.collectAsStateWithLifecycle()
    val cut = remember(clip) { clip?.takeIf { it.cut }?.entries?.mapTo(HashSet()) { it.path }.orEmpty() }
    // One grid for both views keeps selection, keyboard and scrolling identical.
    val grid = rememberLazyGridState()
    val asGrid = settings.filesAsGrid
    LaunchedEffect(tab.id, tab.path) { grid.scrollToItem(0) }
    LaunchedEffect(tab.cursor) {
        val at = entries.indexOfFirst { it.path == tab.cursor }
        val seen = grid.layoutInfo.visibleItemsInfo
        if (at >= 0 && seen.isNotEmpty() && (at <= seen.first().index || at >= seen.last().index)) grid.animateScrollToItem(maxOf(0, at - vm.columns))
    }
    val cells = if (asGrid) GridCells.Adaptive(116.dp) else GridCells.Fixed(1)
    LazyVerticalGrid(cells, Modifier.fillMaxSize(), grid, contentPadding = PaddingValues(6.dp)) {
        items(entries, key = { it.path }, contentType = { asGrid }) { e -> EntryItem(vm, desktop, tab, e, e.path in cut, asGrid, wide) }
    }
    val columns = remember(asGrid) { derivedStateOf { if (asGrid) grid.layoutInfo.visibleItemsInfo.maxOfOrNull { it.column + 1 } ?: 1 else 1 } }
    LaunchedEffect(columns.value) { vm.columns = columns.value }
}

@Composable
private fun EntryItem(vm: FilesViewModel, desktop: Desktop, tab: Tab, e: FileEntry, faded: Boolean, asGrid: Boolean, wide: Boolean) {
    val view = LocalView.current
    val anchor = rememberAnchor()
    val accent = accentColor
    val chosen = e.path in tab.selection
    val group by rememberUpdatedState(if (chosen) tab.selected else listOf(e))
    val menu = entryMenu(vm, desktop, e, group)
    val base = Modifier
        .fillMaxWidth()
        .clip(ControlShape)
        .fileDrop(e.isDir && !chosen) { vm.drop(it, e.path) }
        .background(if (chosen) accent.copy(alpha = 0.17f) else Color.Transparent)
        .alpha(if (faded) 0.5f else 1f)
        .anchor(anchor)
        .semantics { selected = chosen; contentDescription = e.name }
        .hoverTint()
        .itemInput(
            key = e.path,
            onClick = {
                when {
                    !it.touch -> vm.select(e.path, it.toggle, it.range)
                    // On a touch screen a tap opens, unless items are being collected.
                    tab.selection.isEmpty() -> vm.open(e)
                    else -> vm.select(e.path, toggle = true)
                }
            },
            onOpen = { vm.open(e) },
            onMenu = {
                if (!chosen) vm.select(e.path)
                desktop.showMenu(menu, anchor.toRoot(it))
            },
            onDrag = {
                if (!chosen) vm.select(e.path)
                startFileDrag(view, desktop, group, accent.toArgb())
            },
        )
    if (asGrid) {
        Column(base.padding(8.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Box(Modifier.fillMaxWidth().aspectRatio(1.3f), contentAlignment = Alignment.Center) { EntryIcon(e, 48.dp, 256) }
            Text(e.name, style = Type.small, minLines = 2, maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
        }
    } else {
        Row(base.height(if (wide) 34.dp else 46.dp).padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            EntryIcon(e, 20.dp, null)
            Column(Modifier.weight(1f)) {
                Text(e.name, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                if (!wide) Text(listOf(if (e.isDir) "" else bytes(e.size), dateTime(e.modifiedMs)).filter { it.isNotEmpty() }.joinToString("  "), style = Type.small, color = Palette.muted, maxLines = 1)
            }
            if (wide) {
                Text(dateTime(e.modifiedMs), Modifier.width(150.dp), style = Type.small, color = Palette.muted, maxLines = 1)
                Text(if (e.isDir) "" else bytes(e.size), Modifier.width(70.dp), style = Type.small, color = Palette.muted, textAlign = TextAlign.End, maxLines = 1)
            }
        }
    }
}

@Composable
private fun EntryIcon(e: FileEntry, size: Dp, thumbnailPx: Int?) {
    val thumbnails = LocalContainer.current.thumbnails
    val picture by produceState<ImageBitmap?>(null, e, thumbnailPx) { value = thumbnailPx?.let { thumbnails.load(e, it) } }
    val p = picture
    if (p != null) {
        Image(p, null, Modifier.clip(ControlShape), contentScale = ContentScale.Fit)
    } else {
        Glyph(kindIcon(e.kind), size = size, tint = if (e.isDir) accentColor else Palette.muted)
    }
}

@Composable
private fun entryMenu(vm: FilesViewModel, desktop: Desktop, e: FileEntry, group: List<FileEntry>): List<MenuItem?> {
    val local = group.none { isDocument(it.path) }
    val one = group.size == 1
    return buildList {
        if (one) add(MenuItem(text(R.string.open), Icons.ArrowSquareOut, "Enter") { vm.open(e) })
        if (one && e.isDir) add(MenuItem(text(R.string.open_in_tab), Icons.Plus) { vm.newTab(e.path) })
        if (one && !e.isDir) add(MenuItem(text(R.string.open_with), Icons.AppWindow) { desktop.openElsewhere(e, choose = true) })
        if (group.any { !it.isDir }) add(MenuItem(text(R.string.share), Icons.ArrowsOut) { desktop.share(group) })
        add(null)
        add(MenuItem(text(R.string.cut), Icons.Scissors, "Ctrl+X") { vm.copyToClip(cut = true, group) })
        add(MenuItem(text(R.string.copy), Icons.Copy, "Ctrl+C") { vm.copyToClip(cut = false, group) })
        if (one) add(MenuItem(text(R.string.rename), Icons.PencilSimple, "F2") { vm.rename(e) })
        if (local) {
            add(null)
            if (one && e.name.endsWith(".zip", ignoreCase = true)) add(MenuItem(text(R.string.extract), Icons.FileZip) { vm.extract(e) })
            add(MenuItem(text(R.string.compress), Icons.FileZip) { vm.compress(group) })
            if (one) add(MenuItem(text(R.string.add_to_desktop), Icons.Desktop) { desktop.addToDesktop(DesktopItem.FILE + e.path) })
        }
        add(null)
        add(MenuItem(text(R.string.delete), Icons.Trash, "Del", danger = true) { vm.delete(group) })
    }
}

// endregion

@Composable
private fun StatusBar(tab: Tab) {
    val tasks by LocalContainer.current.tasks.running.collectAsStateWithLifecycle()
    val selected = tab.selected
    Row(
        Modifier.fillMaxWidth().height(28.dp).background(Palette.ink.copy(alpha = 0.35f)).padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            if (selected.isEmpty()) text(R.string.item_count, tab.entries.orEmpty().size) else text(R.string.selected_count, selected.size, bytes(selected.sumOf { it.size })),
            Modifier.weight(1f),
            style = Type.small,
            color = Palette.muted,
        )
        tasks.firstOrNull()?.let { t ->
            Text(t.title, style = Type.small)
            Level(t.progress.fraction ?: 0f, t.title, Modifier.width(120.dp))
        }
    }
}

/** Preview and properties of the selected file. */
@Composable
private fun Details(e: FileEntry, modifier: Modifier) {
    val container = LocalContainer.current
    val desktop = container.desktop
    val scope = rememberCoroutineScope()
    val picture by produceState<ImageBitmap?>(null, e) { value = null; value = container.thumbnails.load(e, 720) }
    val snippet by produceState<String?>(null, e) {
        value = null
        if (!e.isDir && !isDocument(e.path) && Desktop.isText(e)) value = runCatching { container.engine.readText(e.path, 4_000).text }.getOrNull()
    }
    val folderSize by produceState<Long?>(null, e) {
        value = null
        if (e.isDir && !isDocument(e.path)) value = runCatching { container.engine.measure(listOf(e.path)).bytesTotal }.getOrNull()
    }
    var hash by remember(e) { mutableStateOf<String?>(null) }
    Column(modifier.fillMaxHeight().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Box(Modifier.fillMaxWidth().aspectRatio(1.3f).clip(ControlShape).background(Palette.ink.copy(alpha = 0.45f)), contentAlignment = Alignment.Center) {
            val p = picture
            val t = snippet
            when {
                p != null -> Image(p, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
                t != null -> Text(t, Modifier.fillMaxSize().padding(10.dp), style = Type.mono.copy(fontSize = Type.small.fontSize, lineHeight = Type.small.lineHeight), color = Palette.muted, overflow = TextOverflow.Clip)
                else -> Glyph(kindIcon(e.kind), size = 48.dp, tint = if (e.isDir) accentColor else Palette.muted)
            }
        }
        Text(e.name, style = Type.strong)
        Property(text(R.string.sort_size), if (e.isDir) folderSize?.let { bytes(it) } ?: "…" else bytes(e.size))
        Property(text(R.string.sort_modified), dateTime(e.modifiedMs))
        if (!isDocument(e.path)) Property(text(R.string.location), e.path.substringBeforeLast('/'))
        if (e.kind != FileKind.FOLDER && !isDocument(e.path)) {
            val h = hash
            if (h != null) Property("SHA-256", h) else {
                NxButton(text(R.string.compute_hash)) {
                    hash = "…"
                    scope.launch { hash = runCatching { container.engine.sha256(e.path) }.onFailure { (it as? Exception)?.let(desktop::report) }.getOrNull() }
                }
            }
        }
    }
}

@Composable
private fun Property(label: String, value: String) = Column {
    Text(label, style = Type.small, color = Palette.muted)
    SelectionContainer { Text(value, style = Type.small) }
}
