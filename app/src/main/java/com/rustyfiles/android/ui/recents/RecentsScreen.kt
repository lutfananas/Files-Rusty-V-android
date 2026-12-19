package com.rustyfiles.android.ui.recents

import com.rustyfiles.android.SHARE_NAME
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.outlined.Info
import com.rustyfiles.android.ui.components.ContextMenu
import com.rustyfiles.android.ui.components.MenuAction
import androidx.compose.material.icons.rounded.History
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.IosShare
import androidx.compose.material.icons.automirrored.rounded.OpenInNew
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.rustyfiles.android.data.FileItem
import com.rustyfiles.android.data.FileKind
import com.rustyfiles.android.data.FileRepository
import com.rustyfiles.android.data.Prefs
import com.rustyfiles.android.ui.LocalAppActions
import com.rustyfiles.android.ui.browse.EmptyState
import com.rustyfiles.android.ui.browse.FileGrid
import com.rustyfiles.android.ui.browse.Opener
import com.rustyfiles.android.ui.browse.collapsed
import com.rustyfiles.android.ui.components.ActionSheet
import com.rustyfiles.android.ui.components.LargeTitle
import com.rustyfiles.android.ui.components.NavBar
import com.rustyfiles.android.ui.components.SearchField
import com.rustyfiles.android.ui.components.Segmented
import com.rustyfiles.android.ui.components.SheetAction
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.components.glass
import java.io.File

private val filters = listOf("All", "Photos", "Videos", "Docs", "Archives")

/** Recents: the newest documents and media of the whole phone (from the media store, no folder walk). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RecentsScreen(bottomPadding: Dp) {
    val ctx = LocalContext.current
    val actions = LocalAppActions.current
    val settings by Prefs.settings.collectAsState()
    val c = Ios.colors
    var items by remember { mutableStateOf<List<FileItem>?>(null) }
    var reload by remember { mutableIntStateOf(0) }
    var refreshing by remember { mutableStateOf(false) }
    var filter by remember { mutableIntStateOf(0) }
    var query by remember { mutableStateOf("") }
    var menu by remember { mutableStateOf<FileItem?>(null) }
    val grid = rememberLazyGridState()
    LaunchedEffect(reload) {
        items = FileRepository.recents(ctx, 300)
        refreshing = false
    }
    val shown = remember(items, filter, query) {
        (items ?: emptyList()).filter {
            val k = it.kind
            when (filter) {
                1 -> k == FileKind.Image
                2 -> k == FileKind.Video
                3 -> k == FileKind.Document || k == FileKind.Pdf || k == FileKind.Text
                4 -> k == FileKind.Archive || k == FileKind.Apk
                else -> true
            } && (query.isBlank() || it.name.contains(query, ignoreCase = true))
        }
    }
    Column(Modifier.fillMaxSize().background(c.background)) {
        NavBar("Recents", grid.collapsed())
        PullToRefreshBox(refreshing, { refreshing = true; reload++ }, Modifier.weight(1f)) {
            FileGrid(
                items = shown,
                mode = settings.viewMode,
                state = grid,
                selection = emptySet(),
                selecting = false,
                onClick = { actions.preview(File(it.path)) },
                onLongClick = { menu = it },
                contentPadding = PaddingValues(bottom = bottomPadding + 16.dp),
                header = {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        Column {
                            LargeTitle("Recents")
                            SearchField(query, { query = it }, modifier = Modifier.padding(horizontal = 16.dp))
                            Box(Modifier.padding(16.dp)) { Segmented(filters, filter, { filter = it }) }
                        }
                    }
                },
                empty = if (items == null) {
                    { Box(Modifier.fillMaxWidth().padding(48.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = c.tint, strokeWidth = 2.dp) } }
                } else {
                    { EmptyState(Icons.Rounded.History, "No Recent Files", "Files you download, receive or create show up here.") }
                },
            )
        }
    }
    LaunchedEffect(menu) {
        val it = menu ?: return@LaunchedEffect
        menu = null
        val f = File(it.path)
        ContextMenu.show(
            top = listOf(
                MenuAction("Show", Icons.Rounded.Folder) { f.parent?.let { p -> actions.showInBrowse(p) } },
                MenuAction("Share", Icons.Rounded.IosShare) { Opener.share(ctx, listOf(f)) },
                MenuAction("Send", Icons.Rounded.Wifi) { actions.sendWithFerry(listOf(it.path)) },
            ),
            groups = listOf(
                listOf(MenuAction("Open With…", Icons.AutoMirrored.Outlined.OpenInNew) { Opener.open(ctx, f) }),
                listOf(MenuAction("Get Info", Icons.Outlined.Info) { actions.info(f) }),
            ),
        )
    }
}
