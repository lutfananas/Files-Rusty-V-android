package dev.nexus.desktop.desktop

import android.view.PointerIcon.TYPE_HORIZONTAL_DOUBLE_ARROW
import android.view.PointerIcon.TYPE_TOP_LEFT_DIAGONAL_DOUBLE_ARROW
import android.view.PointerIcon.TYPE_TOP_RIGHT_DIAGONAL_DOUBLE_ARROW
import android.view.PointerIcon.TYPE_VERTICAL_DOUBLE_ARROW
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerIcon
import androidx.compose.ui.input.pointer.pointerHoverIcon
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import androidx.lifecycle.viewmodel.compose.LocalViewModelStoreOwner
import dev.nexus.desktop.R
import dev.nexus.desktop.apps.AppCenter
import dev.nexus.desktop.apps.Connect
import dev.nexus.desktop.apps.Editor
import dev.nexus.desktop.apps.Files
import dev.nexus.desktop.apps.Monitor
import dev.nexus.desktop.apps.SettingsApp
import dev.nexus.desktop.apps.Viewer
import dev.nexus.desktop.ui.Glyph
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.MenuItem
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.accentColor
import dev.nexus.desktop.ui.glass
import dev.nexus.windowing.Edge
import dev.nexus.windowing.Frame
import dev.nexus.windowing.WindowManager
import dev.nexus.windowing.WindowMode
import dev.nexus.windowing.WindowState

val TASKBAR_HEIGHT = 48.dp

@Composable
fun BoxScope.WindowLayer(desktop: Desktop, wm: WindowManager, workspace: () -> LayoutCoordinates?) {
    var snap by remember { mutableStateOf<WindowMode?>(null) }
    val focused = wm.focused?.id
    snap?.let { SnapPreview(wm, it) }
    val order = wm.windows.withIndex().associate { (i, w) -> w.id to i }
    // Composed in a fixed order; only zIndex changes with the focus, so no window is rebuilt.
    wm.windows.sortedBy { it.id }.forEach { w ->
        key(w.id) {
            val visible = remember { MutableTransitionState(false) }
            visible.targetState = !w.minimized
            val frame = wm.frameOf(w)
            val extra = if (w.mode == WindowMode.FULLSCREEN) TASKBAR_HEIGHT else 0.dp
            AnimatedVisibility(
                visible,
                Modifier
                    .zIndex(order.getValue(w.id) + 1f)
                    .offset(frame.x.dp, frame.y.dp)
                    .wrapContentSize(Alignment.TopStart, unbounded = true)
                    .size(frame.width.dp, frame.height.dp + extra),
                enter = fadeIn(tween(130)) + scaleIn(tween(170), 0.96f),
                exit = fadeOut(tween(110)) + scaleOut(tween(130), 0.94f),
            ) {
                WindowFrame(desktop, wm, w, w.id == focused, workspace) { snap = it }
            }
        }
    }
}

@Composable
private fun SnapPreview(wm: WindowManager, mode: WindowMode) {
    val f = wm.frameOf(WindowState(0, "", title = "", bounds = Frame(0f, 0f, 0f, 0f), minSize = wm.workspace, mode = mode))
    val shape = RoundedCornerShape(12.dp)
    Box(
        Modifier
            .zIndex(1000f)
            .offset(f.x.dp, f.y.dp)
            .size(f.width.dp, f.height.dp)
            .padding(8.dp)
            .background(accentColor.copy(alpha = 0.12f), shape)
            .border(1.5.dp, accentColor.copy(alpha = 0.6f), shape),
    )
}

@Composable
private fun WindowFrame(
    desktop: Desktop,
    wm: WindowManager,
    w: WindowState,
    focused: Boolean,
    workspace: () -> LayoutCoordinates?,
    onSnap: (WindowMode?) -> Unit,
) {
    val floating = w.mode == WindowMode.NORMAL
    val shape = if (floating) RoundedCornerShape(10.dp) else RectangleShape
    val app = InternalApp.ofName(w.app) ?: return
    val owner = remember(w.id) { desktop.storeOwner(w.id) }
    Box(
        Modifier
            .fillMaxSize()
            .testTag("window-${w.id}")
            .then(if (floating) Modifier.shadow(if (focused) 22.dp else 8.dp, shape) else Modifier)
            .pointerInput(w.id) {
                // Seen before the content handles it, so a click both focuses the window and acts.
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    desktop.focus(w.id)
                }
            },
    ) {
        Column(Modifier.fillMaxSize().glass(shape, opacity = if (focused) 0.84f else 0.92f).then(if (floating) Modifier.border(1.dp, Palette.line, shape) else Modifier)) {
            TitleBar(desktop, wm, w, app, focused, workspace, onSnap)
            Box(Modifier.fillMaxSize().background(Palette.surface.copy(alpha = 0.92f))) {
                CompositionLocalProvider(LocalViewModelStoreOwner provides owner) { WindowContent(app, w.id, w.argument) }
            }
        }
        if (floating) Edge.entries.forEach { ResizeHandle(desktop, w.id, it) }
    }
}

@Composable
private fun WindowContent(app: InternalApp, id: Int, argument: String?) = when (app) {
    InternalApp.FILES -> Files(id, argument)
    InternalApp.APPS -> AppCenter()
    InternalApp.MONITOR -> Monitor()
    InternalApp.CONNECT -> Connect()
    InternalApp.EDITOR -> Editor(id, argument)
    InternalApp.VIEWER -> Viewer(id, argument)
    InternalApp.SETTINGS -> SettingsApp()
}

@Composable
private fun TitleBar(
    desktop: Desktop,
    wm: WindowManager,
    w: WindowState,
    app: InternalApp,
    focused: Boolean,
    workspace: () -> LayoutCoordinates?,
    onSnap: (WindowMode?) -> Unit,
) {
    val density = LocalDensity.current
    val anchor = rememberAnchor()
    var pointer by remember { mutableStateOf(Offset.Zero) }
    val state by rememberUpdatedState(wm)
    val ink = if (focused) Palette.text else Palette.muted
    val menu = listOf(
        MenuItem(text(R.string.snap_left), Icons.CaretLeft) { desktop.snap(w.id, WindowMode.SNAP_START) },
        MenuItem(text(R.string.snap_right), Icons.CaretRight) { desktop.snap(w.id, WindowMode.SNAP_END) },
        MenuItem(text(R.string.maximise), Icons.Square) { desktop.snap(w.id, WindowMode.MAXIMIZED) },
        MenuItem(text(R.string.fullscreen), Icons.CornersOut, "F11") { desktop.toggleFullscreen(w.id) },
        null,
        MenuItem(text(R.string.close), Icons.X, "Alt+F4") { desktop.close(w.id) },
    )
    Row(
        Modifier
            .fillMaxWidth()
            .height(WindowManager.TITLE_BAR.dp)
            .anchor(anchor)
            .pointerInput(w.id) {
                detectDragGestures(
                    onDragEnd = {
                        with(density) { state.snapTarget(pointer.x.toDp().value, pointer.y.toDp().value) }?.let { desktop.snap(w.id, it) }
                        onSnap(null)
                    },
                    onDragCancel = { onSnap(null) },
                ) { change, amount ->
                    change.consume()
                    val bar = anchor.coordinates ?: return@detectDragGestures
                    val area = workspace()?.takeIf { it.isAttached && bar.isAttached } ?: return@detectDragGestures
                    pointer = area.localPositionOf(bar, change.position)
                    with(density) {
                        val x = pointer.x.toDp().value
                        desktop.change { it.drag(w.id, amount.x.toDp().value, amount.y.toDp().value, x) }
                        onSnap(state.snapTarget(x, pointer.y.toDp().value))
                    }
                }
            }
            .pointerInput(w.id) {
                detectTapGestures(
                    onDoubleTap = { desktop.toggleMaximize(w.id) },
                    onLongPress = { desktop.showMenu(menu, anchor.toRoot(it)) },
                )
            }
            .padding(start = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(9.dp),
    ) {
        Glyph(app.icon, size = 16.dp, tint = if (focused) accentColor else Palette.muted)
        Text(w.title, Modifier.weight(1f), style = Type.strong, color = ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Row(Modifier.fillMaxHeight()) {
            Caption(Icons.Minus, text(R.string.minimise), ink) { desktop.minimize(w.id) }
            if (w.mode == WindowMode.FULLSCREEN) {
                Caption(Icons.CornersIn, text(R.string.leave_fullscreen), ink) { desktop.toggleFullscreen(w.id) }
            } else if (!wm.compact) {
                val max = w.mode == WindowMode.MAXIMIZED
                Caption(if (max) Icons.Copy else Icons.Square, text(if (max) R.string.restore else R.string.maximise), ink) { desktop.toggleMaximize(w.id) }
            }
            Caption(Icons.X, text(R.string.close), ink) { desktop.close(w.id) }
        }
    }
}

@Composable
private fun Caption(icon: ImageVector, label: String, tint: Color, onClick: () -> Unit) = Box(
    Modifier.fillMaxHeight().width(44.dp).clickable(onClick = onClick).semantics { contentDescription = label },
    contentAlignment = Alignment.Center,
) { Glyph(icon, size = 14.dp, tint = tint) }

@Composable
private fun BoxScope.ResizeHandle(desktop: Desktop, id: Int, edge: Edge) {
    val context = LocalContext.current
    val corner = (edge.left || edge.right) && (edge.top || edge.bottom)
    val along = Modifier.run { if (edge.left || edge.right) fillMaxHeight().width(5.dp) else fillMaxWidth().height(5.dp) }
    val align = when (edge) {
        Edge.LEFT, Edge.TOP, Edge.TOP_LEFT -> Alignment.TopStart
        Edge.RIGHT, Edge.TOP_RIGHT -> Alignment.TopEnd
        Edge.BOTTOM, Edge.BOTTOM_LEFT -> Alignment.BottomStart
        Edge.BOTTOM_RIGHT -> Alignment.BottomEnd
    }
    val cursor = when (edge) {
        Edge.LEFT, Edge.RIGHT -> TYPE_HORIZONTAL_DOUBLE_ARROW
        Edge.TOP, Edge.BOTTOM -> TYPE_VERTICAL_DOUBLE_ARROW
        Edge.TOP_LEFT, Edge.BOTTOM_RIGHT -> TYPE_TOP_LEFT_DIAGONAL_DOUBLE_ARROW
        Edge.TOP_RIGHT, Edge.BOTTOM_LEFT -> TYPE_TOP_RIGHT_DIAGONAL_DOUBLE_ARROW
    }
    Box(
        Modifier
            .align(align)
            // Large enough for a finger only where no control sits.
            .then(if (corner) Modifier.size(if (edge == Edge.BOTTOM_RIGHT || edge == Edge.BOTTOM_LEFT) 16.dp else 8.dp) else along)
            .pointerHoverIcon(PointerIcon(android.view.PointerIcon.getSystemIcon(context, cursor)))
            .pointerInput(id, edge) {
                detectDragGestures { change, amount ->
                    change.consume()
                    desktop.change { it.resize(id, edge, amount.x.toDp().value, amount.y.toDp().value) }
                }
            },
    )
}
