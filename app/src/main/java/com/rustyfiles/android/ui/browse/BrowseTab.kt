package com.rustyfiles.android.ui.browse

import com.rustyfiles.android.SHARE_NAME
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.PhoneAndroid
import androidx.compose.material.icons.rounded.Photo
import androidx.compose.material.icons.rounded.SdCard
import androidx.compose.material.icons.rounded.Star
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.Movie
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.rustyfiles.android.data.FileRepository
import com.rustyfiles.android.data.Format
import com.rustyfiles.android.data.Prefs
import com.rustyfiles.android.data.StorageRoot
import com.rustyfiles.android.ui.components.Cell
import com.rustyfiles.android.ui.components.LargeTitle
import com.rustyfiles.android.ui.components.NavBar
import com.rustyfiles.android.ui.components.Section
import com.rustyfiles.android.ui.components.SettingsIcon
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType
import android.os.Environment
import java.io.File

/** A pane of the Browse tab: its stack, drawn with the iOS push / pop slide. */
@Composable
fun BrowsePane(stack: BrowseStack, bottomPadding: Dp, handleBack: Boolean = true) {
    BackHandler(handleBack && stack.canGoBack) { stack.pop() }
    val lastSize = remember { intArrayOf(stack.stack.size) }
    AnimatedContent(
        targetState = stack.current,
        transitionSpec = {
            val forward = stack.stack.size >= lastSize[0]
            lastSize[0] = stack.stack.size
            if (forward) {
                (slideInHorizontally(tween(320)) { it } + fadeIn(tween(200))) togetherWith (slideOutHorizontally(tween(320)) { -it / 3 } + fadeOut(tween(320)))
            } else {
                (slideInHorizontally(tween(320)) { -it / 3 } + fadeIn(tween(200))) togetherWith (slideOutHorizontally(tween(320)) { it } + fadeOut(tween(320)))
            }
        },
        label = "browse",
    ) { loc ->
        when (loc) {
            Loc.Home -> BrowseHome(stack, bottomPadding)
            is Loc.Folder -> FolderPage(stack, loc, bottomPadding)
            is Loc.Archive -> ArchivePage(stack, loc, bottomPadding)
        }
    }
}

/** The root of Browse: Locations with their space, Favorites, and quick folders (as iOS Files' Browse). */
@Composable
fun BrowseHome(stack: BrowseStack, bottomPadding: Dp) {
    val ctx = LocalContext.current
    val c = Ios.colors
    val settings by Prefs.settings.collectAsState()
    val roots = remember { FileRepository.roots(ctx) }
    val list = rememberLazyListState()
    val collapsed by remember { derivedStateOf { list.firstVisibleItemIndex > 0 || list.firstVisibleItemScrollOffset > 90 } }
    val primary = roots.firstOrNull() ?: StorageRoot("On My Phone", FileRepository.primaryRoot(), false, 0, 0)
    fun openIn(path: String) {
        val root = roots.firstOrNull { path.startsWith(it.path) } ?: primary
        stack.openPath(path, root.path, root.name)
    }

    Column(Modifier.fillMaxSize().background(c.background)) {
        NavBar("Browse", collapsed)
        LazyColumn(state = list, modifier = Modifier.weight(1f)) {
            item { LargeTitle("Browse") }
            item {
                Section(header = "Locations") {
                    roots.forEachIndexed { i, r ->
                        Cell(
                            title = r.name,
                            subtitle = if (r.total > 0) "${Format.size(r.free)} free of ${Format.size(r.total)}" else null,
                            icon = { SettingsIcon(if (r.removable) Icons.Rounded.SdCard else Icons.Rounded.PhoneAndroid, if (r.removable) c.purple else c.gray) },
                            chevron = true,
                            divider = i < roots.lastIndex,
                            onClick = { stack.push(Loc.Folder(r.path, r.path, r.name)) },
                        ) {}
                        if (r.total > 0) {
                            LinearProgressIndicator(
                                progress = { 1f - r.free.toFloat() / r.total },
                                color = c.tint, trackColor = c.fill, strokeCap = StrokeCap.Round, gapSize = 0.dp, drawStopIndicator = {},
                                modifier = Modifier.padding(start = 59.dp, end = 16.dp, bottom = 10.dp).fillMaxWidth().height(4.dp).clip(RoundedCornerShape(2.dp)),
                            )
                        }
                    }
                }
            }
            if (settings.favorites.isNotEmpty()) item {
                Section(header = "Favorites") {
                    settings.favorites.forEachIndexed { i, p ->
                        Cell(File(p).name.ifEmpty { p }, subtitle = p.removePrefix(primary.path).ifEmpty { "/" }, icon = { SettingsIcon(Icons.Rounded.Star, c.yellow) }, chevron = true, divider = i < settings.favorites.lastIndex, onClick = { openIn(p) })
                    }
                }
            }
            item {
                val quick = listOf(
                    Triple("Downloads", Environment.DIRECTORY_DOWNLOADS, Icons.Rounded.Download to c.blue),
                    Triple("Documents", Environment.DIRECTORY_DOCUMENTS, Icons.Rounded.Description to c.indigo),
                    Triple("Pictures", Environment.DIRECTORY_PICTURES, Icons.Rounded.Photo to c.teal),
                    Triple("Camera", Environment.DIRECTORY_DCIM, Icons.Rounded.Photo to c.pink),
                    Triple("Movies", Environment.DIRECTORY_MOVIES, Icons.Rounded.Movie to c.purple),
                    Triple("Music", Environment.DIRECTORY_MUSIC, Icons.Rounded.MusicNote to c.red),
                )
                Section(header = "Folders") {
                    quick.forEach { (name, dir, iv) ->
                        Cell(name, icon = { SettingsIcon(iv.first, iv.second) }, chevron = true, onClick = { openIn(File(primary.path, dir).absolutePath) })
                    }
                    Cell("$SHARE_NAME Inbox", subtitle = "Files received from nearby devices", icon = { SettingsIcon(Icons.Rounded.Wifi, c.tint) }, chevron = true, divider = false, onClick = {
                        File(settings.ferryInbox).mkdirs()
                        openIn(settings.ferryInbox)
                    })
                }
            }
            item {
                Text(
                    "rustyfiles for Android · archives open like folders",
                    style = IosType.footnote, color = c.tertiaryLabel,
                    modifier = Modifier.fillMaxWidth().padding(16.dp),
                    textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                )
                Spacer(Modifier.height(bottomPadding + 16.dp))
            }
        }
    }
}
