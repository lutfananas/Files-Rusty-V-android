package dev.nexus.desktop.desktop

import android.view.Display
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
import androidx.compose.foundation.gestures.awaitDragOrCancellation
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitTouchSlopOrCancellation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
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
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerHoverIcon
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import androidx.lifecycle.compose.collectAsStateWithLifecycle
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
import dev.nexus.desktop.ui.IconAction
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.MenuItem
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.accentColor
import dev.nexus.desktop.ui.backgroundMenu
import dev.nexus.desktop.ui.glass
import dev.nexus.windowing.Edge
import dev.nexus.windowing.Frame
import dev.nexus.windowing.WindowManager
import dev.nexus.windowing.WindowMode
import dev.nexus.windowing.WindowState

private val WindowShape = RoundedCornerShape(16.dp)

@Composable
fun BoxScope.WindowLayer(desktop: Desktop, wm: WindowManager, compact: Boolean, workspace: () -> LayoutCoordinates?) {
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
            // Full screen also covers the dock.
            val full = w.mode == WindowMode.FULLSCREEN
            val left = if (full && !compact) DOCK else 0.dp
            val below = if (full && compact) DOCK_COMPACT else 0.dp
            AnimatedVisibility(
                visible,
                Modifier
                    .zIndex(order.getValue(w.id) + 1f)
                    .offset(frame.x.dp - left, frame.y.dp)
                    .wrapContentSize(Alignment.TopStart, unbounded = true)
                    .size(frame.width.dp + left, frame.height.dp + below),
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
    val shape = WindowShape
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
    val shape = if (floating) WindowShape else RectangleShape
    val owner = remember(w.id) { desktop.storeOwner(w.id) }
    Box(
        Modifier
            .fillMaxSize()
            .testTag("window-${w.id}")
            .then(if (floating) Modifier.shadow(if (focused) 28.dp else 10.dp, shape, clip = false) else Modifier)
            .pointerInput(w.id) {
                // Seen before the content handles it, so a click both focuses the window and acts.
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    desktop.focus(w.id)
                }
            },
    ) {
        Column(Modifier.fillMaxSize().glass(shape, opacity = if (focused) 0.72f else 0.86f).then(if (floating) Modifier.border(1.dp, Palette.line, shape) else Modifier)) {
            TitleBar(desktop, wm, w, focused, workspace, onSnap)
            Box(Modifier.fillMaxSize().background(Palette.surface.copy(alpha = 0.94f))) {
                CompositionLocalProvider(LocalViewModelStoreOwner provides owner) { WindowContent(desktop, w, focused) }
            }
        }
        if (w.resizable) Edge.entries.forEach { ResizeHandle(desktop, w.id, it, workspace) }
    }
}

@Composable
private fun WindowContent(desktop: Desktop, w: WindowState, focused: Boolean) = when (w.internal) {
    InternalApp.FILES -> Files(w.id, w.argument)
    InternalApp.APPS -> AppCenter()
    InternalApp.MONITOR -> Monitor()
    InternalApp.CONNECT -> Connect()
    InternalApp.EDITOR -> Editor(w.id, w.argument)
    InternalApp.VIEWER -> Viewer(w.id, w.argument)
    InternalApp.SETTINGS -> SettingsApp()
    null -> {
        val display by desktop.display.collectAsStateWithLifecycle()
        AppWindow(LocalContainer.current.appWindows, w, focused, keyboardOnPhone = display == Display.DEFAULT_DISPLAY)
    }
}

@Composable
private fun TitleBar(
    desktop: Desktop,
    wm: WindowManager,
    w: WindowState,
    focused: Boolean,
    workspace: () -> LayoutCoordinates?,
    onSnap: (WindowMode?) -> Unit,
) {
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
            .dragWindow(
                w.id,
                workspace,
                onEnd = {
                    state.snapTarget(pointer.x, pointer.y)?.let { desktop.snap(w.id, it) }
                    onSnap(null)
                },
                onCancel = { onSnap(null) },
            ) { at, by ->
                pointer = at
                desktop.change { it.drag(w.id, by.x, by.y, at.x) }
                onSnap(state.snapTarget(at.x, at.y))
            }
            .pointerInput(w.id) { detectTapGestures(onDoubleTap = { desktop.toggleMaximize(w.id) }) }
            .backgroundMenu { desktop.showMenu(menu, anchor.toRoot(it)) }
            .padding(start = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(9.dp),
    ) {
        // Android apps rely on Back, which a mouse does not have.
        if (w.internal == null) IconAction(Icons.CaretLeft, text(R.string.back), size = 30.dp) { desktop.sendBack(w.id) }
        TargetIcon(w.key, 20.dp)
        Text(w.title, Modifier.weight(1f), style = Type.strong, color = ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Row(Modifier.fillMaxHeight()) {
            Caption(Icons.Minus, text(R.string.minimise), ink) { desktop.minimize(w.id) }
            if (w.mode == WindowMode.FULLSCREEN) {
                Caption(Icons.CornersIn, text(R.string.leave_fullscreen), ink) { desktop.toggleFullscreen(w.id) }
            } else if (!wm.compact) {
                val max = w.mode == WindowMode.MAXIMIZED
                Caption(if (max) Icons.Copy else Icons.Square, text(if (max) R.string.restore else R.string.maximise), ink) { desktop.toggleMaximize(w.id) }
            }
            Caption(Icons.X, text(R.string.close), ink, CloseRed) { desktop.close(w.id) }
        }
    }
}

private val CloseRed = Color(0xFFE5383B)

@Composable
private fun Caption(icon: ImageVector, label: String, tint: Color, hover: Color = Palette.text.copy(alpha = 0.12f), onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    Box(
        Modifier
            .fillMaxHeight()
            .width(46.dp)
            .background(if (hovered) hover else Color.Transparent)
            .hoverable(source)
            .clickable(onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) { Glyph(icon, size = 15.dp, tint = if (hovered) Palette.text else tint) }
}

@Composable
private fun BoxScope.ResizeHandle(desktop: Desktop, id: Int, edge: Edge, workspace: () -> LayoutCoordinates?) {
    val context = LocalContext.current
    val corner = (edge.left || edge.right) && (edge.top || edge.bottom)
    // Mostly outside the window, where nothing of its content is lost. A corner reaches further in,
    // but at the top the caption buttons need the room.
    val out = 8.dp
    val size = out + if (!corner) 3.dp else if (edge.top) 6.dp else 14.dp
    val along = Modifier.run { if (edge.left || edge.right) fillMaxHeight().width(size) else fillMaxWidth().height(size) }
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
            .offset(if (edge.left) -out else if (edge.right) out else 0.dp, if (edge.top) -out else if (edge.bottom) out else 0.dp)
            .then(if (corner) Modifier.size(size) else along)
            .pointerHoverIcon(PointerIcon(android.view.PointerIcon.getSystemIcon(context, cursor)))
            // The part outside the window does not focus it by itself.
            .dragWindow(id, workspace, onStart = { desktop.focus(id) }) { _, by -> desktop.change { it.resize(id, edge, by.x, by.y) } },
    )
}

/**
 * Reports drags in dp of the workspace. What is dragged moves along with its window, so a distance
 * measured inside it would be too short, and the window would fall behind the pointer.
 */
@Composable
private fun Modifier.dragWindow(
    id: Int,
    workspace: () -> LayoutCoordinates?,
    onStart: () -> Unit = {},
    onEnd: () -> Unit = {},
    onCancel: () -> Unit = {},
    onDrag: (at: Offset, by: Offset) -> Unit,
): Modifier {
    val anchor = rememberAnchor()
    return anchor(anchor).pointerInput(id) {
        fun inWorkspace(position: Offset): Offset? {
            val own = anchor.coordinates?.takeIf { it.isAttached } ?: return null
            return workspace()?.takeIf { it.isAttached }?.localPositionOf(own, position)?.div(density)
        }
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            var last = inWorkspace(down.position) ?: return@awaitEachGesture
            // A finger trembles, a mouse does not.
            var change = if (down.type == PointerType.Touch) {
                awaitTouchSlopOrCancellation(down.id) { change, _ -> change.consume() }
            } else {
                awaitDragOrCancellation(down.id)?.takeIf { it.pressed }
            } ?: return@awaitEachGesture
            onStart()
            while (true) {
                change.consume()
                // Also at the release: on a busy phone that is the only news of the last distance.
                inWorkspace(change.position)?.let { at ->
                    if (at != last) onDrag(at, at - last)
                    last = at
                }
                if (!change.pressed) return@awaitEachGesture onEnd()
                change = awaitDragOrCancellation(change.id) ?: return@awaitEachGesture onCancel()
            }
        }
    }
}
