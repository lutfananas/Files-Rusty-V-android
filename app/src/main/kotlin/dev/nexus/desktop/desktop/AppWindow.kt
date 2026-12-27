package dev.nexus.desktop.desktop

import android.graphics.SurfaceTexture
import android.view.InputDevice
import android.view.InputEvent
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Surface
import android.view.TextureView
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.changedToDownIgnoreConsumed
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed
import androidx.compose.ui.input.pointer.isAltPressed
import androidx.compose.ui.input.pointer.isCtrlPressed
import androidx.compose.ui.input.pointer.isPrimaryPressed
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.isShiftPressed
import androidx.compose.ui.input.pointer.isTertiaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import dev.nexus.desktop.data.AppWindows
import dev.nexus.desktop.ui.Palette
import dev.nexus.windowing.WindowState

/** Content of a window that shows another app: its picture, with all input passed on. */
@Composable
fun AppWindow(windows: AppWindows, w: WindowState, focused: Boolean, keyboardOnPhone: Boolean) {
    // The app is drawn at the scale of the desktop around it.
    val dpi by rememberUpdatedState((LocalDensity.current.density * 160).toInt())
    var drawn by remember { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    // A NEXUS text field must not keep the keyboard while the keys go to another app.
    LaunchedEffect(focused) { if (focused) focus.clearFocus() }
    Box(Modifier.fillMaxSize().background(Color.Black).testTag("app-${w.id}"), contentAlignment = Alignment.Center) {
        AndroidView(
            factory = { context ->
                TextureView(context).apply {
                    surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                        private var surface: Surface? = null

                        override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
                            surface = Surface(texture).also { windows.show(w.id, it, width, height, dpi, keyboardOnPhone) }
                        }

                        override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) =
                            windows.resize(w.id, width, height, dpi)

                        override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
                            val old = surface
                            windows.hide(w.id) {
                                old?.release()
                                texture.release()
                            }
                            // Released above, once the app's display no longer draws into it.
                            return false
                        }

                        override fun onSurfaceTextureUpdated(texture: SurfaceTexture) {
                            drawn = true
                        }
                    }
                }
            },
            modifier = Modifier.fillMaxSize().pointerInput(w.id) {
                val pointers = PointerForwarder { windows.send(w.id, it) }
                try {
                    awaitPointerEventScope {
                        while (true) {
                            val e = awaitPointerEvent()
                            pointers.forward(e)
                            e.changes.forEach(PointerInputChange::consume)
                        }
                    }
                } finally {
                    pointers.cancel()
                }
            },
        )
        AnimatedVisibility(!drawn, enter = EnterTransition.None, exit = fadeOut()) {
            Box(Modifier.fillMaxSize().background(Palette.surface), contentAlignment = Alignment.Center) { TargetIcon(w.key, 72.dp) }
        }
    }
}

/**
 * Turns pointer events of the desktop into events for an app. Fingers stay fingers. The left mouse
 * button also becomes a finger, because dragging then scrolls lists and pages in every app; the other
 * buttons, the wheel and hovering stay a mouse.
 */
class PointerForwarder(private val send: (InputEvent) -> Unit) {
    private class Finger(val index: Int, var at: Offset)

    private val fingers = linkedMapOf<PointerId, Finger>()
    private var button = 0
    private var hovering = false
    private var downTime = 0L
    private var time = 0L
    private var meta = 0

    fun forward(e: PointerEvent) {
        val first = e.changes.firstOrNull() ?: return
        time = first.uptimeMillis
        val keys = e.keyboardModifiers
        meta = (if (keys.isCtrlPressed) KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON else 0) or
            (if (keys.isShiftPressed) KeyEvent.META_SHIFT_ON or KeyEvent.META_SHIFT_LEFT_ON else 0) or
            (if (keys.isAltPressed) KeyEvent.META_ALT_ON or KeyEvent.META_ALT_LEFT_ON else 0)
        if (first.type != PointerType.Mouse) return touch(e.changes)
        when {
            e.type == PointerEventType.Scroll -> mouse(MotionEvent.ACTION_SCROLL, first.position, first.scrollDelta)
            button != 0 -> {
                if (first.pressed) {
                    mouse(MotionEvent.ACTION_MOVE, first.position)
                } else {
                    button = 0
                    mouse(MotionEvent.ACTION_UP, first.position)
                }
            }
            first.changedToDownIgnoreConsumed() && !e.buttons.isPrimaryPressed && (e.buttons.isSecondaryPressed || e.buttons.isTertiaryPressed) -> {
                button = if (e.buttons.isSecondaryPressed) MotionEvent.BUTTON_SECONDARY else MotionEvent.BUTTON_TERTIARY
                endHover(first.position)
                downTime = time
                mouse(MotionEvent.ACTION_DOWN, first.position)
            }
            first.pressed || fingers.isNotEmpty() -> {
                endHover(first.position)
                touch(e.changes)
            }
            e.type == PointerEventType.Exit -> endHover(first.position)
            else -> {
                if (!hovering) mouse(MotionEvent.ACTION_HOVER_ENTER, first.position)
                hovering = true
                mouse(MotionEvent.ACTION_HOVER_MOVE, first.position)
            }
        }
    }

    /** Ends a gesture that will not be finished, so that the app does not wait for it. */
    fun cancel() {
        if (fingers.isNotEmpty()) finger(MotionEvent.ACTION_CANCEL)
        fingers.clear()
        if (button != 0) mouse(MotionEvent.ACTION_CANCEL, Offset.Zero)
        button = 0
    }

    private fun endHover(at: Offset) {
        if (hovering) mouse(MotionEvent.ACTION_HOVER_EXIT, at)
        hovering = false
    }

    private fun touch(changes: List<PointerInputChange>) {
        var moved = false
        changes.forEach { c ->
            val f = fingers[c.id] ?: return@forEach
            if (f.at != c.position) moved = true
            f.at = c.position
        }
        if (moved) finger(MotionEvent.ACTION_MOVE)
        changes.forEach { c ->
            if (c.changedToDownIgnoreConsumed() && c.id !in fingers) {
                val taken = fingers.values.map { it.index }
                fingers[c.id] = Finger(generateSequence(0) { it + 1 }.first { it !in taken }, c.position)
                if (fingers.size == 1) downTime = time
                finger(if (fingers.size == 1) MotionEvent.ACTION_DOWN else pointer(MotionEvent.ACTION_POINTER_DOWN, c.id))
            } else if (c.changedToUpIgnoreConsumed() && c.id in fingers) {
                finger(if (fingers.size == 1) MotionEvent.ACTION_UP else pointer(MotionEvent.ACTION_POINTER_UP, c.id))
                fingers -= c.id
            }
        }
    }

    private fun pointer(action: Int, id: PointerId) = action or (fingers.keys.indexOf(id) shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)

    private fun finger(action: Int) {
        val all = fingers.values.toList()
        val properties = Array(all.size) { i -> MotionEvent.PointerProperties().apply { id = all[i].index; toolType = MotionEvent.TOOL_TYPE_FINGER } }
        val pressure = if (action == MotionEvent.ACTION_UP) 0f else 1f
        val coords = Array(all.size) { i -> MotionEvent.PointerCoords().apply { x = all[i].at.x; y = all[i].at.y; this.pressure = pressure; size = 1f } }
        emit(MotionEvent.obtain(downTime, time, action, all.size, properties, coords, meta, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0))
    }

    private fun mouse(action: Int, at: Offset, scroll: Offset = Offset.Zero) {
        val properties = arrayOf(MotionEvent.PointerProperties().apply { id = 0; toolType = MotionEvent.TOOL_TYPE_MOUSE })
        val coords = MotionEvent.PointerCoords().apply {
            x = at.x
            y = at.y
            pressure = if (button != 0) 1f else 0f
            // Compose counts downwards, Android away from the user.
            setAxisValue(MotionEvent.AXIS_VSCROLL, -scroll.y)
            setAxisValue(MotionEvent.AXIS_HSCROLL, scroll.x)
        }
        val start = if (button != 0 || action == MotionEvent.ACTION_UP) downTime else time
        emit(MotionEvent.obtain(start, time, action, 1, properties, arrayOf(coords), meta, button, 1f, 1f, 0, 0, InputDevice.SOURCE_MOUSE, 0))
    }

    private fun emit(e: MotionEvent) {
        send(e)
        e.recycle()
    }
}
