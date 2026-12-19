package com.rustyfiles.android.ui.browse

import com.rustyfiles.android.SHARE_NAME
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.outlined.CreateNewFolder
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.FolderZip
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.LibraryAdd
import androidx.compose.material.icons.outlined.StarOutline
import androidx.compose.material.icons.outlined.Unarchive
import androidx.compose.material.icons.outlined.Wifi
import com.rustyfiles.android.ui.components.ContextMenu
import com.rustyfiles.android.ui.components.MenuAction
import androidx.compose.material.icons.rounded.ArrowDownward
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.ContentCut
import androidx.compose.material.icons.rounded.ContentPaste
import androidx.compose.material.icons.rounded.CreateNewFolder
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.DriveFileRenameOutline
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.FolderZip
import androidx.compose.material.icons.rounded.GridView
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.IosShare
import androidx.compose.material.icons.rounded.MoreHoriz
import androidx.compose.material.icons.automirrored.rounded.NoteAdd
import androidx.compose.material.icons.automirrored.rounded.OpenInNew
import androidx.compose.material.icons.rounded.Star
import androidx.compose.material.icons.rounded.StarBorder
import androidx.compose.material.icons.rounded.Unarchive
import androidx.compose.material.icons.automirrored.rounded.ViewList
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.rustyfiles.android.core.RustyCore
import com.rustyfiles.android.data.FileItem
import com.rustyfiles.android.data.FileKind
import com.rustyfiles.android.data.FileRepository
import com.rustyfiles.android.data.Format
import com.rustyfiles.android.data.Notice
import com.rustyfiles.android.data.Operations
import com.rustyfiles.android.data.Prefs
import com.rustyfiles.android.data.SortBy
import com.rustyfiles.android.data.ViewMode
import com.rustyfiles.android.data.sortedBy
import com.rustyfiles.android.ui.LocalAppActions
import com.rustyfiles.android.ui.components.ActionSheet
import com.rustyfiles.android.ui.components.AlertButton
import com.rustyfiles.android.ui.components.BackButton
import com.rustyfiles.android.ui.components.BarButton
import com.rustyfiles.android.ui.components.BarIcon
import com.rustyfiles.android.ui.components.IosAlert
import com.rustyfiles.android.ui.components.LargeTitle
import com.rustyfiles.android.ui.components.NavBar
import com.rustyfiles.android.ui.components.SearchField
import com.rustyfiles.android.ui.components.SheetAction
import com.rustyfiles.android.ui.components.iosTap
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.components.glass
import com.rustyfiles.android.ui.theme.IosType
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.launch
import java.io.File

/** Dialogs a folder page can show. */
private sealed interface Ask {
    data object NewFolder : Ask
    data object NewFile : Ask
    data class Rename(val item: FileItem) : Ask
    data class Delete(val files: List<File>) : Ask
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FolderPage(stack: BrowseStack, loc: Loc.Folder, bottomPadding: androidx.compose.ui.unit.Dp) {
    val ctx = LocalContext.current
    val actions = LocalAppActions.current
    val settings by Prefs.settings.collectAsState()
    val scope = rememberCoroutineScope()
    val c = Ios.colors

    var items by remember(loc.path) { mutableStateOf<List<FileItem>?>(null) }
    var error by remember(loc.path) { mutableStateOf<String?>(null) }
    var refreshing by remember { mutableStateOf(false) }
    var reload by remember { mutableIntStateOf(0) }
    var query by remember(loc.path) { mutableStateOf("") }
    val results = remember(loc.path) { mutableStateListOf<FileItem>() }
    var searching by remember { mutableStateOf(false) }
    var selecting by remember(loc.path) { mutableStateOf(false) }
    val selection = remember(loc.path) { mutableStateListOf<String>() }
    var menu by remember { mutableStateOf(false) }
    var itemMenu by remember { mutableStateOf<FileItem?>(null) }
    var ask by remember { mutableStateOf<Ask?>(null) }
    var field by remember { mutableStateOf("") }
    val grid = rememberLazyGridState()

    LaunchedEffect(loc.path, settings.showHidden, reload) {
        try {
            items = FileRepository.list(loc.path, settings.showHidden)
            error = null
        } catch (e: Exception) {
            error = e.message
            items = emptyList()
        }
        refreshing = false
    }
    LaunchedEffect(loc.path) {
        Operations.changed.collect { if (it == loc.path) reload++ }
    }
    LaunchedEffect(query, loc.path) {
        results.clear()
        if (query.isBlank()) return@LaunchedEffect
        searching = true
        kotlinx.coroutines.delay(250)
        FileRepository.search(loc.path, query, settings.showHidden).collect { results.add(it) }
        searching = false
    }
    BackHandler(selecting) {
        selecting = false
        selection.clear()
    }

    val shown = remember(items, settings.sort, query, results.size) {
        if (query.isNotBlank()) results.toList() else (items ?: emptyList()).sortedBy(settings.sort)
    }

    fun open(it: FileItem) {
        if (selecting) {
            if (it.path in selection) selection.remove(it.path) else selection.add(it.path)
            return
        }
        when {
            it.isDir -> stack.push(Loc.Folder(it.path, loc.rootPath, loc.rootName))
            it.kind == FileKind.Archive && RustyCore.isArchive(it.path) -> stack.push(Loc.Archive(it.path))
            else -> actions.preview(File(it.path))
        }
    }
    val selectedFiles = { selection.map { File(it) } }

    Column(Modifier.fillMaxSize().background(c.background)) {
        NavBar(
            title = loc.title,
            collapsed = grid.collapsed(),
            leading = {
                if (selecting) BarButton(if (selection.size == shown.size && shown.isNotEmpty()) "Deselect All" else "Select All") {
                    if (selection.size == shown.size) selection.clear() else { selection.clear(); selection.addAll(shown.map { it.path }) }
                } else if (stack.canGoBack) BackButton(stack.previousTitle) { stack.pop() }
            },
            trailing = {
                if (selecting) {
                    BarButton("Done", bold = true) { selecting = false; selection.clear() }
                } else {
                    BarButton("Select") { selecting = true }
                    BarIcon(Icons.Rounded.MoreHoriz, "More") { menu = true }
                }
            },
        )
        PullToRefreshBox(isRefreshing = refreshing, onRefresh = { refreshing = true; reload++ }, modifier = Modifier.weight(1f)) {
            FileGrid(
                items = shown,
                mode = settings.viewMode,
                state = grid,
                selection = selection.toSet(),
                selecting = selecting,
                onClick = ::open,
                onLongClick = { if (selecting) open(it) else itemMenu = it },
                contentPadding = PaddingValues(bottom = bottomPadding + 16.dp),
                header = {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        Column {
                            LargeTitle(loc.title)
                            SearchField(query, { query = it }, placeholder = "Search in ${loc.title}", modifier = Modifier.padding(horizontal = 16.dp))
                            if (query.isBlank()) SortBar() else Spacer(Modifier.height(12.dp))
                            if (searching && results.isEmpty()) {
                                Box(Modifier.fillMaxWidth().padding(24.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = c.tint, strokeWidth = 2.dp, modifier = Modifier.size(24.dp)) }
                            }
                        }
                    }
                },
                footer = if (query.isBlank()) "${Format.items(shown.size)}${if (items != null) "" else ""}" else "${results.size} results",
                empty = when {
                    items == null -> { { Box(Modifier.fillMaxWidth().padding(48.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = c.tint, strokeWidth = 2.dp) } } }
                    error != null -> { { EmptyState(title = "Can't open this folder", message = error) } }
                    query.isNotBlank() && !searching -> { { EmptyState(title = "No Results", message = "Nothing in “${loc.title}” matches “$query”.") } }
                    query.isBlank() -> { { EmptyState(icon = Icons.Rounded.Folder, title = "Folder is empty", message = "Paste, extract or receive files with $SHARE_NAME to fill it.") } }
                    else -> null
                },
                meta = if (query.isNotBlank()) { it -> it.file.parent?.removePrefix(loc.path)?.ifEmpty { "/" }?.let { p -> "in $p · ${it.meta()}" } ?: it.meta() } else null,
            )
        }
        // the paste bar (Clipboard), or the selection toolbar
        if (selecting) {
            SelectionToolbar(
                count = selection.size,
                onShare = { Opener.share(ctx, selectedFiles()) },
                onFerry = { actions.sendWithFerry(selection.toList()) },
                onCopy = { Clipboard.set(selectedFiles(), false); selecting = false; selection.clear() },
                onCut = { Clipboard.set(selectedFiles(), true); selecting = false; selection.clear() },
                onCompress = { actions.compress(selectedFiles(), File(loc.path)); selecting = false; selection.clear() },
                onDelete = { ask = Ask.Delete(selectedFiles()) },
            )
        } else if (Clipboard.files.isNotEmpty()) {
            PasteBar(loc.path)
        }
        // the list runs on under the floating tab bar; a bar of the page sits above it
        if (selecting || Clipboard.files.isNotEmpty()) Spacer(Modifier.height(bottomPadding))
    }

    // the ••• menu
    val s = settings
    ActionSheet(
        visible = menu,
        title = loc.title,
        actions = listOf(
            SheetAction("New Folder", Icons.Rounded.CreateNewFolder) { field = "untitled folder"; ask = Ask.NewFolder },
            SheetAction("New Text File", Icons.AutoMirrored.Rounded.NoteAdd) { field = "untitled.txt"; ask = Ask.NewFile },
            SheetAction(if (s.viewMode == ViewMode.List) "View as Icons" else "View as List", if (s.viewMode == ViewMode.List) Icons.Rounded.GridView else Icons.AutoMirrored.Rounded.ViewList) {
                Prefs.update { it.copy(viewMode = if (it.viewMode == ViewMode.List) ViewMode.Grid else ViewMode.List) }
            },
            SheetAction(if (s.showHidden) "Hide Hidden Files" else "Show Hidden Files", if (s.showHidden) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility) {
                Prefs.update { it.copy(showHidden = !it.showHidden) }
            },
            if (loc.path in s.favorites) SheetAction("Remove from Favorites", Icons.Rounded.StarBorder) { Prefs.update { it.copy(favorites = it.favorites - loc.path) } }
            else SheetAction("Add to Favorites", Icons.Rounded.Star) { Prefs.update { it.copy(favorites = it.favorites + loc.path) } },
            SheetAction("Info", Icons.Rounded.Info) { actions.info(File(loc.path)) },
        ),
        onDismiss = { menu = false },
    )

    // long press on an item: the iOS 26 context menu, lifted over the item
    LaunchedEffect(itemMenu) {
        val it = itemMenu ?: return@LaunchedEffect
        itemMenu = null
        val f = File(it.path)
        val here = File(loc.path)
        ContextMenu.show(
            top = listOf(
                MenuAction("Copy", Icons.Rounded.ContentCopy) { Clipboard.set(listOf(f), false) },
                MenuAction("Move", Icons.Rounded.Folder) { Clipboard.set(listOf(f), true) },
                if (it.isDir) MenuAction("Send", Icons.Rounded.Wifi) { actions.sendWithFerry(listOf(it.path)) }
                else MenuAction("Share", Icons.Rounded.IosShare) { Opener.share(ctx, listOf(f)) },
            ),
            groups = listOf(
                buildList {
                    if (!it.isDir) add(MenuAction("Open With…", Icons.AutoMirrored.Outlined.OpenInNew) { Opener.open(ctx, f) })
                    if (!it.isDir) add(MenuAction("Send with $SHARE_NAME", Icons.Outlined.Wifi) { actions.sendWithFerry(listOf(it.path)) })
                },
                buildList {
                    add(MenuAction("Get Info", Icons.Outlined.Info) { actions.info(f) })
                    add(MenuAction("Rename", Icons.Outlined.Edit) { field = it.name; ask = Ask.Rename(it) })
                    if (it.kind == FileKind.Archive && RustyCore.isArchive(it.path)) {
                        add(MenuAction("Extract Here", Icons.Outlined.Unarchive) { extractWithPassword(f, here) })
                    }
                    add(MenuAction("Compress", Icons.Outlined.FolderZip) { actions.compress(listOf(f), here) })
                    add(MenuAction("Duplicate", Icons.Outlined.LibraryAdd) { Operations.copy(listOf(f), here, move = false) })
                    add(MenuAction("New Folder with Item", Icons.Outlined.CreateNewFolder) {
                        scope.launch {
                            try {
                                val dir = FileRepository.createFolder(here.path, FileRepository.freeName(here, "New Folder").name)
                                Operations.copy(listOf(f), dir, move = true)
                            } catch (e: Exception) {
                                Operations.notify(Notice(e.message ?: "The folder could not be created.", isError = true))
                            }
                        }
                    })
                },
                buildList {
                    if (it.isDir) add(
                        if (it.path in s.favorites) MenuAction("Unfavorite", Icons.Outlined.StarOutline) { Prefs.update { p -> p.copy(favorites = p.favorites - it.path) } }
                        else MenuAction("Favorite", Icons.Outlined.StarOutline) { Prefs.update { p -> p.copy(favorites = p.favorites + it.path) } },
                    )
                },
                listOf(MenuAction("Delete", Icons.Outlined.Delete, destructive = true) { ask = Ask.Delete(listOf(f)) }),
            ),
        )
    }

    when (val a = ask) {
        Ask.NewFolder, Ask.NewFile -> IosAlert(
            title = if (a == Ask.NewFolder) "New Folder" else "New Text File",
            field = field, onFieldChange = { field = it },
            buttons = listOf(
                AlertButton("Cancel") {},
                AlertButton("Create", bold = true) {
                    val name = field.trim()
                    scope.launch {
                        try {
                            if (a == Ask.NewFolder) FileRepository.createFolder(loc.path, name) else FileRepository.createFile(loc.path, name)
                            reload++
                        } catch (e: Exception) {
                            Operations.notify(Notice(e.message ?: "Failed", isError = true))
                        }
                    }
                },
            ),
            onDismiss = { ask = null },
        )
        is Ask.Rename -> IosAlert(
            title = "Rename", message = "Enter a new name for “${a.item.name}”.",
            field = field, onFieldChange = { field = it },
            buttons = listOf(
                AlertButton("Cancel") {},
                AlertButton("Rename", bold = true) {
                    val name = field.trim()
                    scope.launch {
                        try {
                            FileRepository.rename(a.item.path, name)
                            reload++
                        } catch (e: Exception) {
                            Operations.notify(Notice(e.message ?: "Failed", isError = true))
                        }
                    }
                },
            ),
            onDismiss = { ask = null },
        )
        is Ask.Delete -> IosAlert(
            title = if (a.files.size == 1) "Delete “${a.files[0].name}”?" else "Delete ${a.files.size} items?",
            message = "This can't be undone.",
            buttons = listOf(
                AlertButton("Cancel") {},
                AlertButton("Delete", bold = true, destructive = true) {
                    Operations.delete(a.files)
                    selecting = false
                    selection.clear()
                },
            ),
            onDismiss = { ask = null },
        )
        null -> {}
    }
}

/** iOS Files' "Sorted by Name" line: tap a key to sort by it, again to flip the order. */
@Composable
private fun SortBar() {
    val c = Ios.colors
    val s by Prefs.settings.collectAsState()
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for (by in SortBy.entries) {
            val sel = s.sort.by == by
            Row(
                Modifier.clip(RoundedCornerShape(50)).background(if (sel) c.tint.copy(alpha = 0.15f) else c.fill)
                    .iosTap({ Prefs.update { st -> st.copy(sort = if (sel) st.sort.copy(descending = !st.sort.descending) else st.sort.copy(by = by, descending = by != SortBy.Name)) } })
                    .padding(horizontal = 12.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(by.name, style = IosType.footnote.copy(fontWeight = if (sel) FontWeight.SemiBold else FontWeight.Normal), color = if (sel) c.tint else c.label)
                if (sel) {
                    Spacer(Modifier.width(3.dp))
                    Icon(if (s.sort.descending) Icons.Rounded.ArrowDownward else Icons.Rounded.ArrowUpward, null, tint = c.tint, modifier = Modifier.size(13.dp))
                }
            }
        }
    }
}

@Composable
fun SelectionToolbar(count: Int, onShare: () -> Unit, onFerry: () -> Unit, onCopy: () -> Unit, onCut: () -> Unit, onCompress: () -> Unit, onDelete: () -> Unit) {
    val c = Ios.colors
    val on = count > 0
    Column(Modifier.padding(horizontal = 16.dp, vertical = 6.dp).fillMaxWidth().glass(RoundedCornerShape(30.dp), elevated = true).padding(vertical = 4.dp)) {
        Text(if (on) "$count selected" else "Select items", style = IosType.caption.copy(fontWeight = FontWeight.SemiBold), color = c.secondaryLabel, modifier = Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp))
        Row(Modifier.fillMaxWidth().height(48.dp), horizontalArrangement = Arrangement.SpaceEvenly, verticalAlignment = Alignment.CenterVertically) {
            ToolIcon(Icons.Rounded.IosShare, "Share", on, onShare)
            ToolIcon(Icons.Rounded.Wifi, "Send", on, onFerry)
            ToolIcon(Icons.Rounded.ContentCopy, "Copy", on, onCopy)
            ToolIcon(Icons.Rounded.ContentCut, "Move", on, onCut)
            ToolIcon(Icons.Rounded.FolderZip, "Compress", on, onCompress)
            ToolIcon(Icons.Rounded.Delete, "Delete", on, onDelete, destructive = true)
        }
    }
}

@Composable
private fun ToolIcon(icon: ImageVector, label: String, enabled: Boolean, onClick: () -> Unit, destructive: Boolean = false) {
    val c = Ios.colors
    Column(Modifier.iosTap(onClick, enabled).padding(horizontal = 6.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Icon(icon, label, tint = if (destructive) c.red else c.label, modifier = Modifier.size(24.dp))
        Text(label, style = IosType.caption2.copy(fontWeight = FontWeight.Medium), color = if (destructive) c.red else c.label)
    }
}

@Composable
private fun PasteBar(dest: String) {
    val c = Ios.colors
    val n = Clipboard.files.size
    Row(
        Modifier.padding(horizontal = 16.dp, vertical = 6.dp).fillMaxWidth().glass(CircleShape, elevated = true).padding(start = 18.dp, end = 6.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(if (Clipboard.move) Icons.Rounded.ContentCut else Icons.Rounded.ContentCopy, null, tint = c.secondaryLabel, modifier = Modifier.size(18.dp))
        Spacer(Modifier.width(8.dp))
        Text(
            "${if (Clipboard.move) "Move" else "Copy"} ${if (n == 1) "“${Clipboard.files[0].name}”" else "$n items"}",
            style = IosType.subhead, color = c.label, maxLines = 1, modifier = Modifier.weight(1f),
        )
        Text("Cancel", style = IosType.subhead, color = c.secondaryLabel, modifier = Modifier.iosTap({ Clipboard.clear() }).padding(horizontal = 10.dp))
        Row(
            Modifier.glass(CircleShape, tint = c.tint).clip(CircleShape).iosTap({
                Operations.copy(Clipboard.files, File(dest), Clipboard.move)
                Clipboard.clear()
            }).padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Icons.Rounded.ContentPaste, null, tint = androidx.compose.ui.graphics.Color.White, modifier = Modifier.size(16.dp))
            Spacer(Modifier.width(6.dp))
            Text("Paste Here", style = IosType.subhead.copy(fontWeight = FontWeight.SemiBold), color = androidx.compose.ui.graphics.Color.White)
        }
    }
}
