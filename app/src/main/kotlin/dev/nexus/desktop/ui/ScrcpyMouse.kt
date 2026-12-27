package dev.nexus.desktop.ui

import android.view.InputDevice
import android.view.MotionEvent
import android.view.MotionEvent.PointerCoords
import android.view.MotionEvent.PointerProperties

/**
 * Gives back the left mouse button. scrcpy sends hovering and the other buttons as a mouse, but the
 * left button as a finger, and with Ctrl or Shift held as two fingers. All of it arrives from one
 * device, while a real touchscreen never hovers as a mouse. So a finger from a device that has
 * acted as a mouse is its left button.
 */
class ScrcpyMouse {
    private var device: Int? = null
    private var finger: Int? = null
    private var released = false

    /** Sees every pointer event, also hovering and scrolling. */
    fun observe(e: MotionEvent) {
        if (e.getToolType(0) == MotionEvent.TOOL_TYPE_MOUSE) device = e.deviceId
    }

    /**
     * Returns the event to use instead of [e]: the same one, a mouse event, or null for a part of a
     * gesture that a mouse does not have. [meta] is the state of the modifier keys, which scrcpy
     * leaves out of its pointer events.
     */
    fun translate(e: MotionEvent, meta: Int): MotionEvent? {
        observe(e)
        val action = e.actionMasked
        if (action == MotionEvent.ACTION_DOWN) {
            finger = if (e.getToolType(0) == MotionEvent.TOOL_TYPE_FINGER && e.deviceId == device) e.getPointerId(0) else null
            released = false
        }
        // Once the button is up, only the second finger is left of the gesture.
        if (released) return null
        val index = e.findPointerIndex(finger ?: return e)
        if (index < 0) return null
        val result = when (action) {
            MotionEvent.ACTION_POINTER_DOWN -> return null
            MotionEvent.ACTION_POINTER_UP -> if (e.actionIndex == index) MotionEvent.ACTION_UP else return null
            else -> action
        }
        if (result == MotionEvent.ACTION_UP || result == MotionEvent.ACTION_CANCEL) {
            finger = null
            released = action == MotionEvent.ACTION_POINTER_UP
        }
        return MotionEvent.obtain(
            e.downTime, e.eventTime, result, 1,
            arrayOf(PointerProperties().apply { id = 0; toolType = MotionEvent.TOOL_TYPE_MOUSE }),
            arrayOf(PointerCoords().also { e.getPointerCoords(index, it) }),
            meta,
            if (result == MotionEvent.ACTION_UP) 0 else MotionEvent.BUTTON_PRIMARY,
            e.xPrecision, e.yPrecision, e.deviceId, e.edgeFlags, InputDevice.SOURCE_MOUSE, e.flags,
        )
    }
}
