package dev.nexus.windowing

import kotlinx.serialization.Serializable
import kotlin.math.abs

enum class WindowMode {
    NORMAL,
    MAXIMIZED,

    /** Left half, or top half when the workspace is taller than wide. */
    SNAP_START,

    /** Right half, or bottom half when the workspace is taller than wide. */
    SNAP_END,

    /** Also covers the taskbar. */
    FULLSCREEN,
}

@Serializable
data class WindowState(
    val id: Int,
    /** App shown in the window: the name of an internal one, or the key of another app. */
    val app: String,
    /** What the app opened, such as a folder or a file. */
    val argument: String? = null,
    val title: String,
    /** Position used in [WindowMode.NORMAL]; kept in the other modes so the window can go back to it. */
    val bounds: Frame,
    val minSize: Size,
    val mode: WindowMode = WindowMode.NORMAL,
    val minimized: Boolean = false,
    /** Mode to return to when leaving [WindowMode.FULLSCREEN]. */
    val beforeFullscreen: WindowMode = WindowMode.NORMAL,
) {
    /** The borders can be dragged. The other modes fill the workspace. */
    val resizable get() = mode != WindowMode.MAXIMIZED && mode != WindowMode.FULLSCREEN
}

data class WindowSpec(
    val app: String,
    val title: String,
    val argument: String? = null,
    val size: Size,
    val minSize: Size,
)

/**
 * Immutable state of the internal window manager. Every operation returns the next state and ignores
 * ids that no longer exist, because pointer events may arrive after a window was closed.
 *
 * [windows] is in z-order: the last one is on top.
 */
@Serializable
data class WindowManager(
    val workspace: Size = Size(0f, 0f),
    val windows: List<WindowState> = emptyList(),
    val nextId: Int = 1,
) {
    /** On a phone-sized workspace floating windows would be unusable, so windows start maximised. */
    val compact get() = workspace.width < COMPACT_WIDTH

    val focused: WindowState? get() = windows.lastOrNull { !it.minimized }

    fun find(id: Int) = windows.find { it.id == id }

    fun open(spec: WindowSpec): WindowManager {
        val w = spec.size.width.coerceIn(spec.minSize.width, maxOf(spec.minSize.width, workspace.width - 2 * CASCADE))
        val h = spec.size.height.coerceIn(spec.minSize.height, maxOf(spec.minSize.height, workspace.height - 2 * CASCADE))
        val window = WindowState(
            id = nextId,
            app = spec.app,
            argument = spec.argument,
            title = spec.title,
            bounds = place(w, h),
            minSize = spec.minSize,
            mode = if (compact) WindowMode.MAXIMIZED else WindowMode.NORMAL,
        )
        return copy(windows = windows + window.copy(bounds = reachable(window.bounds)), nextId = nextId + 1)
    }

    /** Beside the open windows where that hides little of them, and overlapping them in steps otherwise. */
    private fun place(w: Float, h: Float): Frame {
        val open = windows.filter { it.mode == WindowMode.NORMAL && !it.minimized }.map { it.bounds }
        val middle = Frame((workspace.width - w) / 2, (workspace.height - h) / 2, w, h)
        val beside = open.flatMap { listOf(it.right + GAP, it.x - GAP - w) }
            .map { middle.copy(x = it.coerceIn(0f, maxOf(workspace.width - w, 0f))) }.sortedBy { abs(it.x - middle.x) }
        fun hidden(f: Frame) = open.maxOfOrNull {
            val x = minOf(f.right, it.right) - maxOf(f.x, it.x)
            val y = minOf(f.bottom, it.bottom) - maxOf(f.y, it.y)
            if (x > 0 && y > 0) x * y / minOf(f.width * f.height, it.width * it.height) else 0f
        } ?: 0f
        val best = (listOf(middle) + beside).minBy(::hidden)
        if (hidden(best) <= MAX_HIDDEN) return best
        val step = CASCADE * (open.size % 6)
        return middle.copy(x = middle.x + step, y = middle.y + step)
    }

    fun close(id: Int) = copy(windows = windows.filterNot { it.id == id })

    /** Brings a window to the front and restores it when minimised. */
    fun focus(id: Int): WindowManager {
        val w = find(id) ?: return this
        if (w == focused) return this
        return copy(windows = windows - w + w.copy(minimized = false))
    }

    /** A minimised window goes to the bottom, so that the next one takes the focus. */
    fun minimize(id: Int): WindowManager {
        val w = find(id) ?: return this
        return copy(windows = listOf(w.copy(minimized = true)) + (windows - w))
    }

    /** Minimises everything, or restores everything when nothing is visible. */
    fun toggleDesktop(): WindowManager {
        val hide = windows.any { !it.minimized }
        return copy(windows = windows.map { it.copy(minimized = hide) })
    }

    fun toggleMaximize(id: Int) = update(id) {
        it.copy(mode = if (it.mode == WindowMode.MAXIMIZED) WindowMode.NORMAL else WindowMode.MAXIMIZED)
    }

    fun setMode(id: Int, mode: WindowMode) = update(id) { it.copy(mode = mode) }

    fun toggleFullscreen(id: Int) = update(id) {
        if (it.mode == WindowMode.FULLSCREEN) it.copy(mode = it.beforeFullscreen)
        else it.copy(mode = WindowMode.FULLSCREEN, beforeFullscreen = it.mode)
    }

    fun setContent(id: Int, title: String, argument: String?) = update(id) { it.copy(title = title, argument = argument) }

    fun setApp(id: Int, app: String, title: String) = update(id) { it.copy(app = app, title = title) }

    /**
     * Moves a window by a pointer delta. A maximised or snapped window first shrinks back to its
     * floating size, placed so that the pointer keeps its relative position on the title bar.
     */
    fun drag(id: Int, dx: Float, dy: Float, pointerX: Float): WindowManager = update(id) { w ->
        val start = if (w.mode == WindowMode.NORMAL) {
            w.bounds
        } else {
            val shown = frameOf(w)
            val ratio = if (shown.width > 0) ((pointerX - shown.x) / shown.width).coerceIn(0f, 1f) else 0.5f
            w.bounds.copy(x = pointerX - w.bounds.width * ratio, y = shown.y)
        }
        w.copy(mode = WindowMode.NORMAL, bounds = reachable(start.copy(x = start.x + dx, y = start.y + dy)))
    }

    /** Moves a border. A snapped window becomes a floating one of the shape it had. */
    fun resize(id: Int, edge: Edge, dx: Float, dy: Float): WindowManager = update(id) { w ->
        if (!w.resizable) return@update w
        val b = frameOf(w)
        val min = w.minSize
        // The opposite side stays put, also when a limit is reached. The limits keep the minimum size
        // and leave part of the title bar inside the workspace.
        fun limit(value: Float, from: Float, to: Float) = value.coerceIn(from, maxOf(from, to))
        val left = if (edge.left) limit(b.x + dx, minOf(0f, b.x), minOf(b.right - min.width, workspace.width - GRIP)) else b.x
        val top = if (edge.top) limit(b.y + dy, 0f, minOf(b.bottom - min.height, workspace.height - TITLE_BAR)) else b.y
        val right = if (edge.right) limit(b.right + dx, maxOf(b.x + min.width, GRIP), workspace.width) else b.right
        val bottom = if (edge.bottom) limit(b.bottom + dy, b.y + min.height, workspace.height) else b.bottom
        w.copy(mode = WindowMode.NORMAL, bounds = Frame(left, top, right - left, bottom - top))
    }

    /** Keeps every window reachable after a rotation or a move to another display. */
    fun resizeWorkspace(size: Size): WindowManager {
        if (size == workspace || size.width <= 0f || size.height <= 0f) return this
        val next = copy(workspace = size)
        return next.copy(windows = windows.map { w ->
            val b = w.bounds
            val fitted = b.copy(
                width = b.width.coerceIn(minOf(w.minSize.width, size.width), size.width),
                height = b.height.coerceIn(minOf(w.minSize.height, size.height), size.height),
            )
            w.copy(
                bounds = next.reachable(fitted),
                mode = if (next.compact && w.mode == WindowMode.NORMAL) WindowMode.MAXIMIZED else w.mode,
            )
        })
    }

    /** Where the window is drawn. Fullscreen is reported as the workspace; the host adds the taskbar area. */
    fun frameOf(w: WindowState): Frame = when (w.mode) {
        WindowMode.NORMAL -> w.bounds
        WindowMode.MAXIMIZED, WindowMode.FULLSCREEN -> Frame(0f, 0f, workspace.width, workspace.height)
        WindowMode.SNAP_START ->
            if (tall) Frame(0f, 0f, workspace.width, workspace.height / 2)
            else Frame(0f, 0f, workspace.width / 2, workspace.height)
        WindowMode.SNAP_END ->
            if (tall) Frame(0f, workspace.height / 2, workspace.width, workspace.height / 2)
            else Frame(workspace.width / 2, 0f, workspace.width / 2, workspace.height)
    }

    /** Mode that a title-bar drag released at this point asks for, if any. */
    fun snapTarget(x: Float, y: Float): WindowMode? = when {
        y <= SNAP_MARGIN -> WindowMode.MAXIMIZED
        x <= SNAP_MARGIN -> WindowMode.SNAP_START
        x >= workspace.width - SNAP_MARGIN -> WindowMode.SNAP_END
        else -> null
    }

    private val tall get() = workspace.height > workspace.width

    /** The title bar must never leave the workspace, or the window could not be moved back. */
    private fun reachable(f: Frame) = f.copy(
        x = f.x.coerceIn(minOf(GRIP - f.width, 0f), maxOf(workspace.width - GRIP, 0f)),
        y = f.y.coerceIn(0f, maxOf(workspace.height - TITLE_BAR, 0f)),
    )

    private inline fun update(id: Int, change: (WindowState) -> WindowState) =
        copy(windows = windows.map { if (it.id == id) change(it) else it })

    companion object {
        const val TITLE_BAR = 40f
        const val COMPACT_WIDTH = 600f
        private const val CASCADE = 28f
        private const val GAP = 12f
        private const val MAX_HIDDEN = 0.3f
        private const val GRIP = 96f
        private const val SNAP_MARGIN = 6f
    }
}
