package dev.nexus.windowing

import kotlinx.serialization.Serializable

/** All values are in dp, measured inside the workspace (the screen without the taskbar). */
@Serializable
data class Size(val width: Float, val height: Float)

@Serializable
data class Frame(val x: Float, val y: Float, val width: Float, val height: Float) {
    val right get() = x + width
    val bottom get() = y + height
}

/** Which sides follow the pointer while resizing. */
enum class Edge(val left: Boolean = false, val top: Boolean = false, val right: Boolean = false, val bottom: Boolean = false) {
    LEFT(left = true),
    TOP(top = true),
    RIGHT(right = true),
    BOTTOM(bottom = true),
    TOP_LEFT(left = true, top = true),
    TOP_RIGHT(right = true, top = true),
    BOTTOM_LEFT(left = true, bottom = true),
    BOTTOM_RIGHT(right = true, bottom = true),
}
