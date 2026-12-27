package dev.nexus.desktop

import android.app.PendingIntent
import android.content.Intent
import android.graphics.SurfaceTexture
import android.net.Uri
import android.os.Bundle
import android.os.IBinder
import android.view.InputEvent
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Surface
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.test.MouseButton
import androidx.compose.ui.test.click
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performMouseInput
import androidx.compose.ui.test.performTouchInput
import dev.nexus.desktop.host.IWindowHost
import dev.nexus.desktop.host.IWindowHostClient
import dev.nexus.desktop.host.WindowHostProvider
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** Windows of other apps, with a stand-in for the process that owns their displays. */
class AppWindowTest : Screens() {
    private class Host(private val apk: String) : IWindowHost.Stub() {
        val calls = mutableListOf<String>()
        val events = mutableListOf<InputEvent>()
        var client: IWindowHostClient? = null
        private var deaths = mutableListOf<IBinder.DeathRecipient>()
        private var alive = true

        fun die() {
            alive = false
            deaths.forEach { it.binderDied() }
            deaths.clear()
        }

        override fun isBinderAlive() = alive

        override fun linkToDeath(recipient: IBinder.DeathRecipient, flags: Int) {
            deaths += recipient
        }

        override fun apk() = apk

        override fun attach(client: IWindowHostClient) {
            this.client = client
        }

        override fun open(app: PendingIntent, surface: Surface, width: Int, height: Int, dpi: Int, keyboardOnPhone: Boolean): Int {
            calls += "open $width x $height at $dpi"
            return DISPLAY
        }

        override fun launch(display: Int, app: PendingIntent) {
            calls += "launch $display"
        }

        override fun setSurface(display: Int, surface: Surface?) {
            calls += "surface $display ${surface != null}"
        }

        override fun resize(display: Int, width: Int, height: Int, dpi: Int) {
            calls += "resize $display to $width x $height"
        }

        override fun close(display: Int) {
            calls += "close $display"
        }

        override fun input(display: Int, event: InputEvent) {
            events += if (event is MotionEvent) MotionEvent.obtain(event) else event
        }
    }

    private val windows get() = desktop.windows.value
    private val mine get() = ui.activity.applicationInfo.sourceDir
    private lateinit var host: Host

    private fun connect() {
        host = Host(mine)
        assertTrue(WindowHostProvider.accept(host, mine))
        waitFor("host") { container.appWindows.available.value }
    }

    private fun openApp(): Int {
        ui.runOnUiThread { desktop.start(Intent(Intent.ACTION_VIEW, Uri.parse("https://example.org")), "Example") }
        waitFor("window") { windows.windows.isNotEmpty() }
        val id = windows.focused!!.id
        // There is no hardware renderer here that would hand out the surface.
        ui.runOnUiThread { container.appWindows.show(id, Surface(SurfaceTexture(0)), 460, 720, 160, false) }
        waitFor("display") { "open 460 x 720 at 160" in host.calls }
        ui.waitForIdle()
        return id
    }

    @After fun disconnect() {
        if (::host.isInitialized) host.die()
    }

    @Test fun `an app gets a window that moves, resizes, minimises, maximises and closes`() {
        connect()
        val id = openApp()
        shot("app-window")
        val start = windows.find(id)!!.bounds
        ui.onNodeWithText("Example").performTouchInput {
            down(center)
            repeat(8) { moveBy(Offset(-20f, 5f)) }
            up()
        }
        ui.waitForIdle()
        assertTrue(windows.find(id)!!.bounds.x < start.x - 80)
        ui.onNodeWithContentDescription("Maximise").performClick()
        assertEquals(dev.nexus.windowing.WindowMode.MAXIMIZED, windows.find(id)!!.mode)
        ui.onNodeWithContentDescription("Restore").performClick()

        ui.runOnUiThread { container.appWindows.resize(id, 500, 700, 160) }
        waitFor("new size") { "resize $DISPLAY to 500 x 700" in host.calls }

        ui.onNodeWithContentDescription("Minimise").performClick()
        ui.waitForIdle()
        assertNull(windows.focused)
        // The dock names a window whose app is not known yet by its title.
        ui.onNodeWithContentDescription("Example").performClick()
        ui.waitForIdle()
        assertEquals(id, windows.focused?.id)

        ui.onNodeWithContentDescription("Close").performClick()
        waitFor("display to close") { "close $DISPLAY" in host.calls }
        assertTrue(windows.windows.isEmpty())
    }

    @Test fun `a window and its borders stay under the pointer`() {
        connect()
        val id = openApp()
        val density = ui.activity.resources.displayMetrics.density
        val start = windows.find(id)!!.bounds
        fun drag(from: Offset) {
            // The desktop itself does not move, unlike the window.
            ui.onRoot().performMouseInput {
                moveTo(from)
                press()
            }
            repeat(5) {
                ui.onRoot().performMouseInput { moveBy(Offset(-10f, -5f) * density) }
                ui.waitForIdle()
            }
            // A busy phone reports the last distance only with the release.
            ui.onRoot().performMouseInput {
                updatePointerBy(Offset(-10f, -5f) * density)
                release()
            }
            ui.waitForIdle()
        }
        val frame = ui.onNodeWithTag("window-$id").fetchSemanticsNode().boundsInRoot
        drag(Offset(frame.center.x, frame.top + 20 * density))
        val moved = windows.find(id)!!.bounds
        assertEquals(start.x - 60, moved.x, 1f)
        assertEquals(start.y - minOf(30f, start.y), moved.y, 1f)
        val now = ui.onNodeWithTag("window-$id").fetchSemanticsNode().boundsInRoot
        drag(Offset(now.right + 4 * density, now.bottom + 4 * density))
        val sized = windows.find(id)!!.bounds
        assertEquals(moved.width - 60, sized.width, 1f)
        assertEquals(moved.height - 30, sized.height, 1f)
    }

    @Test fun `keys reach the app, window shortcuts do not`() {
        connect()
        val id = openApp()
        press(KeyEvent.KEYCODE_A)
        press(KeyEvent.KEYCODE_C, CTRL)
        ui.runOnUiThread { assertTrue(desktop.back()) }
        val keys = host.events.filterIsInstance<KeyEvent>()
        assertEquals(
            listOf(KeyEvent.KEYCODE_A, KeyEvent.KEYCODE_C, KeyEvent.KEYCODE_BACK).flatMap { listOf(it to KeyEvent.ACTION_DOWN, it to KeyEvent.ACTION_UP) },
            keys.map { it.keyCode to it.action },
        )
        assertTrue(keys[2].isCtrlPressed)
        press(KeyEvent.KEYCODE_F4, ALT)
        waitFor("display to close") { "close $DISPLAY" in host.calls }
        assertNull(windows.find(id))
    }

    @Test fun `the left mouse button becomes a finger and the rest stays a mouse`() {
        connect()
        val id = openApp()
        val app = ui.onNodeWithTag("app-$id")
        fun seen() = host.events.filterIsInstance<MotionEvent>().also { host.events.clear() }

        app.performMouseInput { moveTo(center); press(); moveBy(Offset(0f, 40f)); release() }
        val left = seen().filter { it.getToolType(0) == MotionEvent.TOOL_TYPE_FINGER }
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP), left.map { it.actionMasked })
        assertEquals(40f, left.last().y - left.first().y, 0.5f)
        assertTrue(left.all { it.downTime == left.first().downTime })

        app.performMouseInput { click(center, MouseButton.Secondary) }
        val right = seen().filter { it.buttonState == MotionEvent.BUTTON_SECONDARY }
        assertEquals(MotionEvent.ACTION_DOWN, right.first().actionMasked)
        assertEquals(MotionEvent.TOOL_TYPE_MOUSE, right.first().getToolType(0))

        app.performMouseInput { scroll(3f) }
        val wheel = seen().single { it.actionMasked == MotionEvent.ACTION_SCROLL }
        // Down in Compose is towards the user in Android.
        assertTrue(wheel.getAxisValue(MotionEvent.AXIS_VSCROLL) < 0)
    }

    @Test fun `two fingers stay two fingers`() {
        connect()
        val id = openApp()
        ui.onNodeWithTag("app-$id").performTouchInput {
            down(0, Offset(50f, 50f)); down(1, Offset(150f, 150f)); moveTo(1, Offset(200f, 200f)); up(0); up(1)
        }
        val e = host.events.filterIsInstance<MotionEvent>()
        assertEquals(
            listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_MOVE, MotionEvent.ACTION_POINTER_UP, MotionEvent.ACTION_UP),
            e.map { it.actionMasked },
        )
        assertEquals(1, e.last().getPointerId(0))
    }

    @Test fun `the window closes with the app and with the host`() {
        connect()
        openApp()
        host.client!!.onAppChanged(DISPLAY, "org.example.app")
        host.client!!.onAppChanged(DISPLAY, null)
        waitFor("window to close") { windows.windows.isEmpty() }
        assertNull(desktop.message.value)
        openApp()
        host.die()
        waitFor("window to close") { windows.windows.isEmpty() }
        assertFalse(container.appWindows.available.value)
    }

    @Test fun `without a host the user decides`() {
        ui.runOnUiThread { desktop.start(Intent(Intent.ACTION_VIEW, Uri.parse("https://example.org"))) }
        waitForText("Open without a window?")
        shot("app-no-host")
        assertTrue(windows.windows.isEmpty())
        ui.onNodeWithText("Turn on windows").performClick()
        ui.waitForIdle()
        assertNotNull(windows.windows.find { it.app == "CONNECT" })
    }

    @Test fun `only one current host is accepted, and only from the shell`() {
        val stale = Host("/data/app/old/base.apk")
        assertFalse(WindowHostProvider.accept(stale, mine))
        connect()
        assertFalse(WindowHostProvider.accept(Host(mine), mine))
        host.die()
        connect()
        // This test does not run as the shell user.
        assertThrows(SecurityException::class.java) {
            ui.activity.contentResolver.call(Uri.parse("content://${WindowHostProvider.AUTHORITY}"), WindowHostProvider.ATTACH, null, Bundle())
        }
    }

    private companion object {
        const val DISPLAY = 42
    }
}
