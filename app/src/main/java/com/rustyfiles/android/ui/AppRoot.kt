package com.rustyfiles.android.ui

import androidx.compose.animation.core.spring
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.runtime.snapshotFlow
import com.rustyfiles.android.SHARE_NAME
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.shape.CircleShape
import com.rustyfiles.android.ui.components.glass
import com.rustyfiles.android.ui.components.dialogFill
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.History
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.VerticalSplit
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.rustyfiles.android.data.FileRepository
import com.rustyfiles.android.data.Format
import com.rustyfiles.android.data.Notice
import com.rustyfiles.android.data.Operations
import com.rustyfiles.android.ferry.FerryManager
import com.rustyfiles.android.ui.browse.BrowsePane
import com.rustyfiles.android.ui.browse.BrowseStack
import com.rustyfiles.android.ui.browse.CompressSheet
import com.rustyfiles.android.ui.browse.InfoSheet
import com.rustyfiles.android.ui.browse.PasswordPrompt
import com.rustyfiles.android.ui.browse.PreviewScreen
import com.rustyfiles.android.ui.components.Banner
import com.rustyfiles.android.ui.components.TabBar
import com.rustyfiles.android.ui.components.TabBarSpace
import com.kyant.backdrop.backdrops.layerBackdrop
import com.kyant.backdrop.backdrops.rememberLayerBackdrop
import com.rustyfiles.android.ui.components.liquidGlass
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.asPaddingValues
import com.rustyfiles.android.ui.components.TabItem
import com.rustyfiles.android.ui.components.iosPress
import com.rustyfiles.android.ui.components.iosTap
import com.rustyfiles.android.ui.ferry.FerryScreen
import com.rustyfiles.android.ui.ferry.FerrySendSheet
import com.rustyfiles.android.ui.ferry.OfferCard
import com.rustyfiles.android.ui.ferry.PairingPrompt
import com.rustyfiles.android.ui.recents.RecentsScreen
import com.rustyfiles.android.ui.settings.SettingsScreen
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType
import kotlinx.coroutines.delay
import java.io.File

/** What the activity hands the interface: the tab to show, files shared into the app, and the permission requests. */
class Shell(
    val hasAllFiles: Boolean,
    val requestAllFiles: () -> Unit,
    val requestNotifications: () -> Unit,
    val requestLocalNetwork: () -> Unit,
)

/**
 * The app: a tab bar on phones (Browse, Recents, Ferry, Settings), a sidebar with optional dual panes on tablets and unfolded
 * foldables (Android 17 lets every app be resized, so the layout follows the window's width, not the device).
 */
@Composable
fun AppRoot(shell: Shell, tabRequest: String?, shared: List<String>?, onSharedHandled: () -> Unit) {
    val c = Ios.colors
    val ctx = LocalContext.current
    var tab by rememberSaveable { mutableStateOf("browse") }
    val left = remember { BrowseStack() }
    val right = remember { BrowseStack() }
    var dual by rememberSaveable { mutableStateOf(false) }
    var preview by remember { mutableStateOf<File?>(null) }
    var info by remember { mutableStateOf<File?>(null) }
    var compress by remember { mutableStateOf<Pair<List<File>, File>?>(null) }
    var ferrySend by remember { mutableStateOf<Pair<List<String>, Boolean>?>(null) }
    var webShare by remember { mutableStateOf<List<String>?>(null) }
    var notice by remember { mutableStateOf<Notice?>(null) }
    val ferry by FerryManager.state.collectAsState()
    val ops by Operations.operations.collectAsState()

    LaunchedEffect(tabRequest) { if (tabRequest != null) tab = tabRequest }
    LaunchedEffect(shared) {
        if (!shared.isNullOrEmpty()) {
            ferrySend = shared to true
            onSharedHandled()
        }
    }
    LaunchedEffect(Unit) {
        Operations.notices.collect {
            notice = it
            delay(if (it.isError) 4500 else 3000)
            if (notice == it) notice = null
        }
    }

    val actions = remember {
        AppActions(
            preview = { preview = it },
            sendWithFerry = { ferrySend = it to false },
            shareWithBrowser = { webShare = it },
            info = { info = it },
            compress = { files, dir -> compress = files to dir },
            showInBrowse = { path ->
                val roots = FileRepository.roots(ctx)
                val root = roots.firstOrNull { path.startsWith(it.path) } ?: roots.firstOrNull()
                if (root != null) left.openPath(path, root.path, root.name)
                tab = "browse"
            },
        )
    }

    val tabs = listOf(
        TabItem("browse", "Browse", Icons.Rounded.Folder),
        TabItem("recents", "Recents", Icons.Rounded.History),
        TabItem("ferry", SHARE_NAME, Icons.Rounded.Wifi, badge = ferry.offers.size),
        TabItem("settings", "Settings", Icons.Rounded.Settings),
    )

    // phones: the tabs are pages side by side, swiped like the Claude app; the tab bar's glass drop follows the swipe
    val pager = rememberPagerState(initialPage = tabs.indexOfFirst { it.key == tab }.coerceAtLeast(0)) { tabs.size }
    LaunchedEffect(tab) {
        val i = tabs.indexOfFirst { it.key == tab }.coerceAtLeast(0)
        if (pager.currentPage != i && !pager.isScrollInProgress) pager.animateScrollToPage(i, animationSpec = spring(dampingRatio = 0.86f, stiffness = 380f))
    }
    LaunchedEffect(pager) {
        snapshotFlow { pager.settledPage }.collect { tab = tabs[it].key }
    }

    // everything the floating glass (tab bar, operations, banners, offers) refracts: the content under it
    val backdrop = rememberLayerBackdrop()
    val navInset = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    androidx.compose.runtime.CompositionLocalProvider(LocalAppActions provides actions) {
        BoxWithConstraints(Modifier.fillMaxSize().background(c.background)) {
            val wide = maxWidth >= 840.dp
            val opsBar = ops.isNotEmpty()
            Box(Modifier.fillMaxSize().layerBackdrop(backdrop).background(c.background)) {
                if (wide) {
                    Row(Modifier.fillMaxSize()) {
                        Sidebar(tabs, tab, dual, onDual = { dual = !dual }) { tab = it }
                        Box(Modifier.weight(1f)) {
                            Content(tab, left, right, dual && tab == "browse", navInset, shell)
                        }
                    }
                } else {
                    HorizontalPager(pager, Modifier.fillMaxSize(), key = { tabs[it].key }) { page ->
                        Content(tabs[page].key, left, right, false, TabBarSpace + navInset, shell)
                    }
                }
            }
            androidx.compose.runtime.CompositionLocalProvider(com.rustyfiles.android.ui.components.LocalBackdrop provides backdrop) {
            if (!wide) TabBar(tabs, tab, onSelect = { tab = it }, modifier = Modifier.align(Alignment.BottomCenter), position = pager.currentPage + pager.currentPageOffsetFraction)
            // operations, above the tab bar
            Column(Modifier.align(Alignment.BottomCenter).padding(bottom = if (wide) 16.dp + navInset else TabBarSpace + navInset + 4.dp).widthIn(max = 520.dp).fillMaxWidth()) {
                AnimatedVisibility(opsBar, enter = slideInVertically { it } + fadeIn(), exit = slideOutVertically { it } + fadeOut()) {
                    Column(
                        Modifier.padding(horizontal = 16.dp).fillMaxWidth().liquidGlass(RoundedCornerShape(28.dp), tint = c.dialogFill(true)).padding(vertical = 8.dp, horizontal = 4.dp),
                    ) {
                        ops.take(3).forEach { op ->
                            Column(Modifier.padding(horizontal = 16.dp, vertical = 6.dp)) {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Column(Modifier.weight(1f)) {
                                        Text(op.title, style = IosType.subhead.copy(fontWeight = FontWeight.SemiBold), color = c.label, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                        Text(
                                            when {
                                                op.error != null -> op.error
                                                op.finished -> "Done"
                                                op.total > 0 -> "${Format.size(op.done)} of ${Format.size(op.total)}${if (op.current.isNotEmpty()) " · ${op.current}" else ""}"
                                                else -> "Preparing…"
                                            },
                                            style = IosType.caption, color = if (op.error != null) c.red else c.secondaryLabel, maxLines = 1, overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                    if (!op.finished) Icon(Icons.Rounded.Close, "Cancel", tint = c.secondaryLabel, modifier = Modifier.size(22.dp).iosTap({ Operations.cancel(op.id) }))
                                }
                                Spacer(Modifier.height(6.dp))
                                LinearProgressIndicator(
                                    progress = { if (op.finished && op.error == null) 1f else op.fraction },
                                    color = if (op.error != null) c.red else if (op.finished) c.green else c.tint,
                                    trackColor = c.fill, strokeCap = StrokeCap.Round, gapSize = 0.dp, drawStopIndicator = {},
                                    modifier = Modifier.fillMaxWidth().height(4.dp),
                                )
                            }
                        }
                    }
                }
            }
            // incoming Ferry offers, as AirDrop asks: over everything
            val offer = ferry.offers.firstOrNull()
            AnimatedVisibility(offer != null, enter = fadeIn(), exit = fadeOut()) {
                Box(
                    Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.35f)).clickable(remember { MutableInteractionSource() }, null) {},
                    contentAlignment = Alignment.Center,
                ) {
                    AnimatedVisibility(offer != null, enter = scaleIn(initialScale = 0.9f) + fadeIn(), exit = scaleOut(targetScale = 0.9f) + fadeOut()) {
                        if (offer != null) Box(Modifier.padding(24.dp)) {
                            OfferCard(
                                offer.fromName, offer.fromId, offer.fromOs, offer.trusted,
                                what = if (offer.names.size == 1) offer.names[0] else "${offer.names[0]} and ${offer.names.size - 1} more",
                                detail = "${Format.items(offer.fileCount.toInt()).replace("item", "file")} · ${Format.size(offer.totalBytes)}",
                                onDecline = { FerryManager.reject(offer) },
                                onAccept = { FerryManager.accept(offer) },
                            )
                        }
                    }
                }
            }
            Box(Modifier.align(Alignment.TopCenter).widthIn(max = 560.dp)) {
                Banner(notice?.text, notice?.isError == true, action = notice?.folder?.let { "Show" }) {
                    notice?.folder?.let { actions.showInBrowse(it) }
                    notice = null
                }
            }
            // long-press menus, above everything in the window
            com.rustyfiles.android.ui.components.ContextMenuHost()
            }
        }

        preview?.let { f ->
            androidx.compose.ui.window.Dialog(
                onDismissRequest = { preview = null },
                properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
            ) { PreviewScreen(f) { preview = null } }
        }
        info?.let { InfoSheet(it) { info = null } }
        compress?.let { (files, dir) -> CompressSheet(files, dir) { compress = null } }
        ferrySend?.let { (paths, external) ->
            FerrySendSheet(paths, external, onBrowser = { ferrySend = null; webShare = paths }) { ferrySend = null }
        }
        webShare?.let { com.rustyfiles.android.ui.share.WebShareSheet(it, { webShare = null }) }
        PasswordPrompt()
        PairingPrompt()
    }
}

@Composable
private fun Content(tab: String, left: BrowseStack, right: BrowseStack, dual: Boolean, bottom: androidx.compose.ui.unit.Dp, shell: Shell) {
    val c = Ios.colors
    when (tab) {
        "browse" -> if (dual) {
            Row(Modifier.fillMaxSize()) {
                Box(Modifier.weight(1f)) { BrowsePane(left, bottom, handleBack = true) }
                Box(Modifier.width(0.5.dp).fillMaxHeight().background(c.separator))
                Box(Modifier.weight(1f)) { BrowsePane(right, bottom, handleBack = false) }
            }
        } else BrowsePane(left, bottom)
        "recents" -> RecentsScreen(bottom)
        "ferry" -> FerryScreen(bottom, shell.requestLocalNetwork)
        "settings" -> SettingsScreen(bottom, shell.hasAllFiles, shell.requestAllFiles, shell.requestNotifications)
    }
}

/** iPadOS-style sidebar for wide windows. */
@Composable
private fun Sidebar(tabs: List<TabItem>, selected: String, dual: Boolean, onDual: () -> Unit, onSelect: (String) -> Unit) {
    val c = Ios.colors
    // iPadOS 26: the sidebar floats as a glass panel inset from the window's edges
    Column(
        Modifier.width(280.dp).fillMaxHeight().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Vertical + WindowInsetsSides.Start))
            .padding(10.dp).glass(RoundedCornerShape(30.dp), elevated = true).padding(top = 12.dp),
    ) {
        Text("rustyfiles", style = IosType.title2, color = c.label, modifier = Modifier.padding(horizontal = 20.dp, vertical = 12.dp))
        tabs.forEach { t ->
            val sel = t.key == selected
            Row(
                Modifier.padding(horizontal = 10.dp, vertical = 2.dp).fillMaxWidth().clip(CircleShape)
                    .background(if (sel) c.tint.copy(alpha = 0.15f) else Color.Transparent).iosPress({ onSelect(t.key) }).padding(horizontal = 12.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(t.icon, null, tint = c.tint, modifier = Modifier.size(22.dp))
                Spacer(Modifier.width(12.dp))
                Text(t.label, style = IosType.body.copy(fontWeight = if (sel) FontWeight.SemiBold else FontWeight.Normal), color = c.label, modifier = Modifier.weight(1f))
                if (t.badge > 0) Text("${t.badge}", style = IosType.footnote.copy(fontWeight = FontWeight.SemiBold), color = c.red)
            }
        }
        Spacer(Modifier.weight(1f))
        Row(
            Modifier.padding(10.dp).fillMaxWidth().clip(CircleShape).background(if (dual) c.tint.copy(alpha = 0.15f) else c.fill).iosPress(onDual).padding(horizontal = 16.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Icons.Rounded.VerticalSplit, null, tint = c.tint, modifier = Modifier.size(22.dp))
            Spacer(Modifier.width(12.dp))
            Text(if (dual) "Dual Pane: On" else "Dual Pane: Off", style = IosType.subhead, color = c.label)
        }
        Spacer(Modifier.height(16.dp))
    }
}
