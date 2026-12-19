package com.rustyfiles.android.ui.browse

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Archive
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.automirrored.rounded.OpenInNew
import androidx.compose.material.icons.rounded.Unarchive
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.rustyfiles.android.core.RustyCore
import com.rustyfiles.android.core.RustyException
import com.rustyfiles.android.data.ArchiveRepository
import com.rustyfiles.android.data.ArchiveTree
import com.rustyfiles.android.data.FileItem
import com.rustyfiles.android.data.Format
import com.rustyfiles.android.data.Notice
import com.rustyfiles.android.data.Operations
import com.rustyfiles.android.data.Prefs
import com.rustyfiles.android.data.sortedBy
import com.rustyfiles.android.ui.LocalAppActions
import com.rustyfiles.android.ui.components.ActionSheet
import com.rustyfiles.android.ui.components.AlertButton
import com.rustyfiles.android.ui.components.BackButton
import com.rustyfiles.android.ui.components.BarButton
import com.rustyfiles.android.ui.components.IosAlert
import com.rustyfiles.android.ui.components.LargeTitle
import com.rustyfiles.android.ui.components.NavBar
import com.rustyfiles.android.ui.components.PillButton
import com.rustyfiles.android.ui.components.SearchField
import com.rustyfiles.android.ui.components.SheetAction
import com.rustyfiles.android.ui.components.iosTap
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/** Passwords asked for archives, remembered for this run (per archive path), as rustyfiles does. */
object Passwords {
    val known = mutableStateMapOf<String, String>()

    /** The one password question on screen, if any: the archive's name and what to do with the answer. */
    var asking by mutableStateOf<Pair<String, (String?) -> Unit>?>(null)

    fun ask(archive: String, wrong: Boolean = false, then: (String?) -> Unit) {
        asking = (File(archive).name + if (wrong) "\u0000wrong" else "") to then
    }
}

/** Extracts with the password it needs: asks for it first when the archive is protected. Smart: a folder named after the archive. */
fun extractWithPassword(archive: File, dest: File, only: List<String>? = null) {
    kotlinx.coroutines.CoroutineScope(Dispatchers.Main).launch {
        val needs = withContext(Dispatchers.IO) {
            try {
                RustyCore.needsPassword(archive.absolutePath)
            } catch (e: RustyException) {
                e.code == RustyException.PASSWORD_REQUIRED
            } catch (e: Exception) {
                false
            }
        }
        val known = Passwords.known[archive.absolutePath]
        if (needs && known == null) {
            Passwords.ask(archive.absolutePath) { pw ->
                if (pw != null) {
                    Passwords.known[archive.absolutePath] = pw
                    Operations.extract(archive, dest, pw, only, smart = only == null)
                }
            }
        } else {
            Operations.extract(archive, dest, known, only, smart = only == null)
        }
    }
}

/** The password question, drawn once by the app's shell. */
@Composable
fun PasswordPrompt() {
    val a = Passwords.asking ?: return
    var pw by remember(a) { mutableStateOf("") }
    val wrong = a.first.endsWith("\u0000wrong")
    IosAlert(
        title = if (wrong) "Wrong Password" else "Password Required",
        message = "Enter the password for “${a.first.removeSuffix("\u0000wrong")}”.",
        field = pw,
        onFieldChange = { pw = it },
        fieldPlaceholder = "Password",
        password = true,
        buttons = listOf(AlertButton("Cancel") { a.second(null) }, AlertButton("OK", bold = true) { a.second(pw) }),
        onDismiss = { Passwords.asking = null },
    )
}

/** Archives in memory per path, so going into a folder of an archive and back does not list it again. */
private val trees = HashMap<String, ArchiveTree>()

/**
 * An archive opened like a folder (rustyfiles' signature): browse it, open a member (extracted to the cache), extract some or all.
 */
@Composable
fun ArchivePage(stack: BrowseStack, loc: Loc.Archive, bottomPadding: Dp) {
    val ctx = LocalContext.current
    val actions = LocalAppActions.current
    val settings by Prefs.settings.collectAsState()
    val scope = rememberCoroutineScope()
    val c = Ios.colors
    val archive = File(loc.archive)
    var tree by remember(loc.archive) { mutableStateOf(trees[loc.archive]) }
    var error by remember(loc.archive) { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var query by remember(loc) { mutableStateOf("") }
    var selecting by remember(loc) { mutableStateOf(false) }
    val selection = remember(loc) { mutableStateListOf<String>() }
    var itemMenu by remember { mutableStateOf<FileItem?>(null) }
    var opening by remember { mutableStateOf<String?>(null) }
    val grid = rememberLazyGridState()

    LaunchedEffect(loc.archive, attempt) {
        if (tree != null && attempt == 0) return@LaunchedEffect
        error = null
        try {
            val t = ArchiveRepository.open(loc.archive, Passwords.known[loc.archive])
            trees[loc.archive] = t
            tree = t
        } catch (e: RustyException) {
            if (e.code == RustyException.PASSWORD_REQUIRED || e.code == RustyException.PASSWORD_WRONG) {
                Passwords.ask(loc.archive, wrong = e.code == RustyException.PASSWORD_WRONG) { pw ->
                    if (pw == null) stack.pop() else {
                        Passwords.known[loc.archive] = pw
                        attempt++
                    }
                }
            } else error = e.message
        } catch (e: Exception) {
            error = e.message
        }
    }
    BackHandler(selecting) { selecting = false; selection.clear() }

    val items = remember(tree, loc.inside, query, settings.sort) {
        val all = tree?.list(loc.inside) ?: emptyList()
        (if (query.isBlank()) all else all.filter { it.name.contains(query, ignoreCase = true) }).sortedBy(settings.sort)
    }

    fun openMember(it: FileItem, preview: Boolean = true) {
        opening = it.name
        scope.launch {
            try {
                val f = withContext(Dispatchers.IO) { Operations.extractToCache(ctx.cacheDir, archive, it.path, Passwords.known[loc.archive]) }
                if (preview) actions.preview(f) else Opener.open(ctx, f)
            } catch (e: RustyException) {
                if (e.code == RustyException.PASSWORD_REQUIRED || e.code == RustyException.PASSWORD_WRONG) {
                    Passwords.ask(loc.archive, wrong = e.code == RustyException.PASSWORD_WRONG) { pw -> if (pw != null) { Passwords.known[loc.archive] = pw; openMember(it, preview) } }
                } else Operations.notify(Notice(e.message ?: "Could not open", isError = true))
            } catch (e: Exception) {
                Operations.notify(Notice(e.message ?: "Could not open", isError = true))
            }
            opening = null
        }
    }

    fun click(it: FileItem) {
        if (selecting) {
            if (it.path in selection) selection.remove(it.path) else selection.add(it.path)
        } else if (it.isDir) stack.push(Loc.Archive(loc.archive, it.path)) else openMember(it)
    }

    val dest = archive.parentFile ?: File(com.rustyfiles.android.data.FileRepository.primaryRoot())

    Column(Modifier.fillMaxSize().background(c.background)) {
        NavBar(
            title = loc.title,
            collapsed = grid.collapsed(),
            leading = { if (stack.canGoBack) BackButton(stack.previousTitle) { stack.pop() } },
            trailing = {
                if (selecting) BarButton("Done", bold = true) { selecting = false; selection.clear() }
                else BarButton("Select", enabled = tree != null) { selecting = true }
            },
        )
        Box(Modifier.weight(1f)) {
            FileGrid(
                items = items,
                mode = settings.viewMode,
                state = grid,
                selection = selection.toSet(),
                selecting = selecting,
                onClick = ::click,
                onLongClick = { if (selecting) click(it) else itemMenu = it },
                contentPadding = PaddingValues(bottom = bottomPadding + 16.dp),
                header = {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        Column {
                            LargeTitle(loc.title)
                            if (loc.inside.isEmpty()) ArchiveSummary(archive, tree) { extractWithPassword(archive, dest) }
                            SearchField(query, { query = it }, placeholder = "Search in ${loc.title}", modifier = Modifier.padding(horizontal = 16.dp))
                            Spacer(Modifier.height(12.dp))
                        }
                    }
                },
                footer = tree?.let { t -> if (t.truncated) "Showing the first 500,000 entries" else Format.items(items.size) },
                empty = when {
                    error != null -> { { EmptyState(icon = Icons.Rounded.Archive, title = "Can't open this archive", message = error) } }
                    tree == null -> { { Box(Modifier.fillMaxWidth().padding(48.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = c.tint, strokeWidth = 2.dp) } } }
                    else -> { { EmptyState(icon = Icons.Rounded.Archive, title = if (query.isBlank()) "Empty" else "No Results") } }
                },
            )
            opening?.let {
                Box(Modifier.align(Alignment.Center).clip(RoundedCornerShape(14.dp)).background(c.elevated).padding(20.dp), contentAlignment = Alignment.Center) {
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        CircularProgressIndicator(color = c.tint, strokeWidth = 2.dp, modifier = Modifier.size(28.dp))
                        Spacer(Modifier.height(10.dp))
                        Text("Opening “$it”…", style = IosType.footnote, color = c.secondaryLabel)
                    }
                }
            }
        }
        if (selecting) {
            Column(Modifier.fillMaxWidth().background(c.bar)) {
                HorizontalDivider(thickness = 0.5.dp, color = c.separator)
                Row(Modifier.fillMaxWidth().padding(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    PillButton(
                        if (selection.isEmpty()) "Extract" else "Extract ${selection.size}",
                        icon = Icons.Rounded.Unarchive,
                        enabled = selection.isNotEmpty(),
                        modifier = Modifier.weight(1f),
                    ) {
                        extractWithPassword(archive, dest, selection.toList())
                        selecting = false
                        selection.clear()
                    }
                }
            }
        }
        Spacer(Modifier.height(bottomPadding))
    }

    itemMenu?.let { it ->
        val list = buildList {
            if (!it.isDir) add(SheetAction("Quick Look", Icons.Rounded.Visibility) { openMember(it, true) })
            if (!it.isDir) add(SheetAction("Open With…", Icons.AutoMirrored.Rounded.OpenInNew) { openMember(it, false) })
            add(SheetAction("Extract to “${dest.name}”", Icons.Rounded.Unarchive) { extractWithPassword(archive, dest, listOf(it.path)) })
        }
        ActionSheet(true, it.name, if (it.isDir) null else "${Format.size(it.size)}${if (it.encrypted) " · encrypted" else ""}", list) { itemMenu = null }
    }
}

@Composable
private fun ArchiveSummary(archive: File, tree: ArchiveTree?, onExtractAll: () -> Unit) {
    val c = Ios.colors
    Row(
        Modifier.padding(horizontal = 16.dp).padding(bottom = 12.dp).fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(c.card).padding(14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(44.dp).clip(RoundedCornerShape(10.dp)).background(c.tint.copy(alpha = 0.15f)), contentAlignment = Alignment.Center) {
            Icon(if (Passwords.known.containsKey(archive.absolutePath)) Icons.Rounded.Lock else Icons.Rounded.Archive, null, tint = c.tint)
        }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(archive.extension.uppercase() + " archive", style = IosType.subhead.copy(fontWeight = FontWeight.SemiBold), color = c.label)
            Text(
                if (tree == null) Format.size(archive.length()) else "${Format.items(tree.fileCount)} · ${Format.size(tree.totalSize)} → ${Format.size(archive.length())}",
                style = IosType.footnote, color = c.secondaryLabel,
            )
        }
        Text(
            "Extract",
            style = IosType.subhead.copy(fontWeight = FontWeight.SemiBold),
            color = Color.White,
            modifier = Modifier.clip(RoundedCornerShape(50)).background(c.tint).iosTap(onExtractAll).padding(horizontal = 14.dp, vertical = 7.dp),
        )
    }
}
