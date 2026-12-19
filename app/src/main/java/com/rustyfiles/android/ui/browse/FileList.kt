package com.rustyfiles.android.ui.browse

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import com.rustyfiles.android.ui.components.ContextMenu
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.FolderOff
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.rustyfiles.android.data.FileItem
import com.rustyfiles.android.data.Format
import com.rustyfiles.android.data.ViewMode
import com.rustyfiles.android.ui.components.FileIcon
import com.rustyfiles.android.ui.components.iosPress
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType

fun FileItem.meta(): String = when {
    isDir && childCount >= 0 -> listOf(Format.date(modified), Format.items(childCount)).filter { it.isNotEmpty() }.joinToString(" · ")
    isDir -> Format.date(modified)
    else -> listOf(Format.date(modified), Format.size(size)).filter { it.isNotEmpty() }.joinToString(" · ")
}

/** Whether the large title has scrolled under the bar (then the bar shows the small title). */
@Composable
fun LazyGridState.collapsed(): Boolean {
    val v by remember { derivedStateOf { firstVisibleItemIndex > 0 || firstVisibleItemScrollOffset > 90 } }
    return v
}

@Composable
private fun SelectMark(selected: Boolean) {
    val c = Ios.colors
    Box(
        Modifier.size(24.dp).clip(CircleShape)
            .then(if (selected) Modifier.background(c.tint) else Modifier.border(1.5.dp, c.tertiaryLabel, CircleShape)),
        contentAlignment = Alignment.Center,
    ) {
        if (selected) Icon(Icons.Rounded.Check, null, tint = Color.White, modifier = Modifier.size(16.dp))
    }
}

@Composable
fun FileRow(item: FileItem, selecting: Boolean, selected: Boolean, onClick: () -> Unit, onLongClick: () -> Unit, divider: Boolean = true, meta: String = item.meta()) {
    val c = Ios.colors
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Column(Modifier.fillMaxWidth().onGloballyPositioned { bounds = it.boundsInRoot() }.iosPress(onClick, { ContextMenu.lastAnchor = bounds; onLongClick() })) {
        Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 12.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            AnimatedVisibility(selecting, enter = expandHorizontally(), exit = shrinkHorizontally()) {
                Row { SelectMark(selected); Spacer(Modifier.width(12.dp)) }
            }
            FileIcon(item, 44.dp)
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(item.name, style = IosType.body, color = c.label, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                Text(meta, style = IosType.footnote, color = c.secondaryLabel, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            if (item.isDir && !selecting) Icon(Icons.Rounded.ChevronRight, null, tint = c.tertiaryLabel, modifier = Modifier.size(22.dp))
        }
        if (divider) HorizontalDivider(thickness = 0.5.dp, color = c.separator, modifier = Modifier.padding(start = if (selecting) 108.dp else 72.dp))
    }
}

@Composable
fun FileTile(item: FileItem, selecting: Boolean, selected: Boolean, onClick: () -> Unit, onLongClick: () -> Unit) {
    val c = Ios.colors
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Column(
        Modifier.fillMaxWidth().onGloballyPositioned { bounds = it.boundsInRoot() }.clip(RoundedCornerShape(12.dp))
            .iosPress(onClick, { ContextMenu.lastAnchor = bounds; onLongClick() }).padding(vertical = 10.dp, horizontal = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box {
            FileIcon(item, 76.dp)
            if (selecting) Box(Modifier.align(Alignment.BottomEnd).padding(2.dp)) { SelectMark(selected) }
        }
        Spacer(Modifier.height(6.dp))
        Text(item.name, style = IosType.footnote.copy(fontWeight = FontWeight.Medium), color = c.label, maxLines = 2, overflow = TextOverflow.MiddleEllipsis, textAlign = TextAlign.Center)
        Text(if (item.isDir) (if (item.childCount >= 0) Format.items(item.childCount) else "") else Format.size(item.size), style = IosType.caption2, color = c.secondaryLabel, maxLines = 1)
    }
}

/**
 * A folder's items as an iOS list (inset, rounded) or icon grid. `header` scrolls with the items (large title, search, sort).
 */
@Composable
fun FileGrid(
    items: List<FileItem>,
    mode: ViewMode,
    state: LazyGridState,
    selection: Set<String>,
    selecting: Boolean,
    onClick: (FileItem) -> Unit,
    onLongClick: (FileItem) -> Unit,
    contentPadding: PaddingValues,
    header: LazyGridScope.() -> Unit,
    footer: String? = null,
    empty: (@Composable () -> Unit)? = null,
    meta: ((FileItem) -> String)? = null,
) {
    val c = Ios.colors
    LazyVerticalGrid(
        columns = if (mode == ViewMode.Grid) GridCells.Adaptive(108.dp) else GridCells.Fixed(1),
        state = state,
        contentPadding = contentPadding,
        modifier = Modifier.fillMaxSize().background(c.background),
        horizontalArrangement = Arrangement.spacedBy(if (mode == ViewMode.Grid) 4.dp else 0.dp),
    ) {
        header()
        if (items.isEmpty() && empty != null) {
            item(span = { GridItemSpan(maxLineSpan) }) { empty() }
        }
        if (mode == ViewMode.List) {
            itemsIndexed(items) { i, it ->
                val shape = when {
                    items.size == 1 -> RoundedCornerShape(12.dp)
                    i == 0 -> RoundedCornerShape(topStart = 12.dp, topEnd = 12.dp)
                    i == items.lastIndex -> RoundedCornerShape(bottomStart = 12.dp, bottomEnd = 12.dp)
                    else -> RoundedCornerShape(0.dp)
                }
                Box(Modifier.padding(horizontal = 16.dp).clip(shape).background(c.card)) {
                    FileRow(it, selecting, it.path in selection, { onClick(it) }, { onLongClick(it) }, divider = i < items.lastIndex, meta = meta?.invoke(it) ?: it.meta())
                }
            }
        } else {
            items(items, key = { it.path }) {
                Box(Modifier.padding(horizontal = 4.dp)) { FileTile(it, selecting, it.path in selection, { onClick(it) }, { onLongClick(it) }) }
            }
        }
        if (footer != null && items.isNotEmpty()) {
            item(span = { GridItemSpan(maxLineSpan) }) {
                Text(footer, style = IosType.footnote, color = c.secondaryLabel, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth().padding(vertical = 14.dp))
            }
        }
    }
}

private fun <T> LazyGridScope.itemsIndexed(list: List<T>, content: @Composable (Int, T) -> Unit) {
    items(list.size, key = { (list[it] as? FileItem)?.path ?: it }, span = { GridItemSpan(maxLineSpan) }) { content(it, list[it]) }
}

@Composable
fun EmptyState(icon: ImageVector = Icons.Rounded.FolderOff, title: String, message: String? = null, action: (@Composable () -> Unit)? = null) {
    val c = Ios.colors
    Column(Modifier.fillMaxWidth().padding(horizontal = 40.dp, vertical = 64.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Icon(icon, null, tint = c.tertiaryLabel, modifier = Modifier.size(56.dp))
        Spacer(Modifier.height(12.dp))
        Text(title, style = IosType.title3, color = c.label, textAlign = TextAlign.Center)
        if (message != null) {
            Spacer(Modifier.height(6.dp))
            Text(message, style = IosType.subhead, color = c.secondaryLabel, textAlign = TextAlign.Center)
        }
        if (action != null) {
            Spacer(Modifier.height(16.dp))
            action()
        }
    }
}
