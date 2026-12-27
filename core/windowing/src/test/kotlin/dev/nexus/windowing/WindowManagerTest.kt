package dev.nexus.windowing

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.random.Random

class WindowManagerTest {
    private val spec = WindowSpec("files", "Files", size = Size(800f, 500f), minSize = Size(360f, 240f))
    private val desk = WindowManager().resizeWorkspace(Size(1280f, 752f))

    @Test fun `new windows are centred, cascaded and focused`() {
        val s = desk.open(spec).open(spec)
        assertEquals(Frame(240f, 126f, 800f, 500f), s.find(1)!!.bounds)
        assertEquals(268f, s.find(2)!!.bounds.x)
        assertEquals(2, s.focused!!.id)
    }

    @Test fun `narrow windows open side by side while there is room`() {
        val narrow = spec.copy(size = Size(400f, 700f))
        val s = desk.open(narrow).open(narrow).open(narrow).open(narrow)
        val x = (1..4).map { s.find(it)!!.bounds.x }
        assertEquals(listOf(440f, 852f, 28f), x.take(3))
        // No room is left, so the fourth one overlaps.
        assertTrue(x[3] in 441f..852f)
        // A little less room is still better used than overlapped in steps.
        val wide = spec.copy(size = Size(460f, 700f))
        assertEquals(listOf(410f, 820f), desk.open(wide).open(wide).windows.map { it.bounds.x })
        // A minimised window takes no room.
        assertEquals(440f, s.minimize(1).minimize(4).open(narrow).focused!!.bounds.x)
    }

    @Test fun `windows start maximised on a phone`() {
        val s = WindowManager().resizeWorkspace(Size(411f, 850f)).open(spec)
        assertEquals(Frame(0f, 0f, 411f, 850f), s.frameOf(s.focused!!))
    }

    @Test fun `focus follows minimise, restore and close`() {
        var s = desk.open(spec).open(spec).open(spec).minimize(3)
        assertEquals(2, s.focused!!.id)
        s = s.focus(1)
        assertEquals(listOf(3, 2, 1), s.windows.map { it.id })
        s = s.focus(3)
        assertEquals(3, s.focused!!.id)
        assertFalse(s.find(3)!!.minimized)
        assertNull(s.close(1).close(2).close(3).focused)
    }

    @Test fun `maximise and fullscreen return to the previous place`() {
        val s = desk.open(spec)
        val before = s.frameOf(s.focused!!)
        val max = s.toggleMaximize(1)
        assertEquals(Frame(0f, 0f, 1280f, 752f), max.frameOf(max.focused!!))
        assertEquals(WindowMode.MAXIMIZED, max.toggleFullscreen(1).toggleFullscreen(1).focused!!.mode)
        val back = max.toggleMaximize(1)
        assertEquals(before, back.frameOf(back.focused!!))
    }

    @Test fun `dragging a maximised window restores it under the pointer`() {
        val s = desk.open(spec).toggleMaximize(1).drag(1, 0f, 10f, pointerX = 1280f * 0.75f)
        val b = s.focused!!.bounds
        assertEquals(WindowMode.NORMAL, s.focused!!.mode)
        assertEquals(0.75f, (960f - b.x) / b.width, 0.001f)
        assertEquals(10f, b.y)
    }

    @Test fun `resizing stops at the minimum without moving the far side`() {
        val s = desk.open(spec).resize(1, Edge.TOP_LEFT, 5000f, 5000f)
        assertEquals(Frame(680f, 386f, 360f, 240f), s.focused!!.bounds)
        val t = desk.open(spec).resize(1, Edge.BOTTOM_RIGHT, -5000f, -5000f)
        assertEquals(Frame(240f, 126f, 360f, 240f), t.focused!!.bounds)
    }

    @Test fun `a snapped window can be resized from its place`() {
        val s = desk.open(spec).setMode(1, WindowMode.SNAP_START).resize(1, Edge.RIGHT, 200f, 0f).focused!!
        assertEquals(WindowMode.NORMAL, s.mode)
        assertEquals(Frame(0f, 0f, 840f, 752f), s.bounds)
        val full = desk.open(spec).toggleMaximize(1)
        assertEquals(full, full.resize(1, Edge.RIGHT, -200f, 0f))
    }

    @Test fun `snapping splits along the longer side`() {
        val wide = desk.open(spec).setMode(1, WindowMode.SNAP_END)
        assertEquals(Frame(640f, 0f, 640f, 752f), wide.frameOf(wide.focused!!))
        val tall = wide.resizeWorkspace(Size(700f, 1000f))
        assertEquals(Frame(0f, 500f, 700f, 500f), tall.frameOf(tall.focused!!))
        assertEquals(WindowMode.MAXIMIZED, desk.snapTarget(600f, 0f))
        assertEquals(WindowMode.SNAP_START, desk.snapTarget(2f, 300f))
        assertNull(desk.snapTarget(600f, 300f))
    }

    @Test fun `show desktop toggles`() {
        val s = desk.open(spec).open(spec).toggleDesktop()
        assertNull(s.focused)
        assertEquals(2, s.toggleDesktop().focused!!.id)
    }

    @Test fun `unknown ids are ignored`() {
        val s = desk.open(spec)
        assertEquals(s, s.focus(9).minimize(9).drag(9, 1f, 1f, 0f).resize(9, Edge.LEFT, 1f, 1f).close(9).toggleMaximize(9))
    }

    @Test fun `title bars stay reachable under any sequence of operations`() {
        val r = Random(42)
        var s = desk
        repeat(20_000) {
            val id = r.nextInt(1, maxOf(2, s.nextId))
            fun d() = r.nextFloat() * 3000 - 1500
            s = when (r.nextInt(9)) {
                0 -> if (s.windows.size < 8) s.open(spec) else s.close(id)
                1 -> s.focus(id)
                2 -> s.minimize(id)
                3 -> s.toggleMaximize(id)
                4 -> s.resizeWorkspace(Size(300f + r.nextFloat() * 2000, 200f + r.nextFloat() * 1200))
                5, 6 -> s.drag(id, d(), d(), r.nextFloat() * s.workspace.width)
                else -> s.resize(id, Edge.entries.random(r), d(), d())
            }
            s.windows.forEach {
                val b = it.bounds
                assertTrue("$b in ${s.workspace}", b.width > 0 && b.height > 0)
                assertTrue("$b in ${s.workspace}", b.y >= 0 && b.y < s.workspace.height)
                assertTrue("$b in ${s.workspace}", b.right > 0 && b.x < s.workspace.width)
            }
            assertEquals(s.windows.size, s.windows.distinctBy { it.id }.size)
        }
    }
}
