package dev.nexus.desktop

import android.app.AppOpsManager
import android.content.Context
import android.os.Process
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.MotionEvent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.junit4.AndroidComposeTestRule
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onRoot
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.rules.ActivityScenarioRule
import com.github.takahirom.roborazzi.captureRoboImage
import org.junit.Before
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowEnvironment
import java.io.File

/** Runs the real activity with the real Rust engine on a small set of files. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w1280dp-h800dp-land-mdpi")
abstract class Screens {
    @get:Rule val ui: AndroidComposeTestRule<ActivityScenarioRule<DesktopActivity>, DesktopActivity> = createAndroidComposeRule<DesktopActivity>()

    protected val container get() = ApplicationProvider.getApplicationContext<Context>().container
    protected val desktop get() = container.desktop
    protected val home get() = File(container.files.home)

    @Before fun prepare() {
        val context = ApplicationProvider.getApplicationContext<Context>()
        shadowOf(context.getSystemService(AppOpsManager::class.java))
            .setMode("android:manage_external_storage", Process.myUid(), context.packageName, AppOpsManager.MODE_ALLOWED)
        ShadowEnvironment.addExternalDir("primary")
        for (d in listOf("Download", "Documents", "Pictures", "DCIM", "Music", "Movies")) File(home, d).mkdirs()
        File(home, "Documents/Laporan 2026.txt").writeText("Baris satu\nBaris dua\n")
        File(home, "Documents/main.rs").writeText("fn main() {\n    println!(\"halo\");\n}\n")
        File(home, "Documents/Anggaran.xlsx").writeBytes(ByteArray(48_000))
        File(home, "Documents/Kontrak").mkdirs()
        File(home, "Download/arsip.zip").writeBytes(ByteArray(1_200_000))
        waitFor("desktop") { container.settings.state.value != null }
        desktop.resumes.value++
        container.files.refreshPlaces()
        ui.waitForIdle()
    }

    protected fun waitFor(what: String, condition: () -> Boolean) {
        try {
            ui.waitUntil(15_000) { ui.waitForIdle(); condition() }
        } catch (e: Throwable) {
            shot("failure-${what.replace(' ', '-')}")
            throw AssertionError("Timed out waiting for $what", e)
        }
    }

    protected fun waitForText(text: String) = waitFor(text) { ui.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty() }

    protected fun waitForItem(name: String) = waitFor(name) { ui.onAllNodesWithContentDescription(name).fetchSemanticsNodes().isNotEmpty() }

    protected fun gone(name: String) = waitFor("$name to disappear") { ui.onAllNodesWithContentDescription(name).fetchSemanticsNodes().isEmpty() }

    protected fun shot(name: String) {
        ui.waitForIdle()
        // Wallpaper and icons are made on other threads.
        Thread.sleep(500)
        ui.waitForIdle()
        ui.onRoot().captureRoboImage("build/screenshots/$name.png")
    }

    /** A key press as it arrives from a hardware keyboard or from scrcpy. */
    protected fun press(key: Int, meta: Int = 0) = ui.runOnUiThread {
        for (action in listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) {
            ui.activity.dispatchKeyEvent(
                KeyEvent(0, 0, action, key, 0, meta, KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, InputDevice.SOURCE_KEYBOARD),
            )
        }
    }

    /** One pointer event with one entry per finger. */
    protected fun pointer(action: Int, tool: Int, at: List<Offset>, device: Int = SCRCPY) = ui.runOnUiThread {
        val source = if (tool == MotionEvent.TOOL_TYPE_MOUSE) InputDevice.SOURCE_MOUSE else InputDevice.SOURCE_TOUCHSCREEN
        val properties = Array(at.size) { i -> MotionEvent.PointerProperties().apply { id = i; toolType = tool } }
        val coords = Array(at.size) { i -> MotionEvent.PointerCoords().apply { x = at[i].x; y = at[i].y; pressure = 1f } }
        val now = SystemClock.uptimeMillis()
        if (action == MotionEvent.ACTION_DOWN) downTime = now
        val e = MotionEvent.obtain(downTime, now, action, at.size, properties, coords, 0, 0, 1f, 1f, device, 0, source, 0)
        if (action == MotionEvent.ACTION_HOVER_MOVE) ui.activity.dispatchGenericMotionEvent(e) else ui.activity.dispatchTouchEvent(e)
        e.recycle()
    }

    private var downTime = 0L

    /** The left mouse button as scrcpy sends it: hovering as a mouse, then the click as a finger. */
    protected fun scrcpyClick(at: Offset, modifier: Int = 0) {
        val finger = MotionEvent.TOOL_TYPE_FINGER
        pointer(MotionEvent.ACTION_HOVER_MOVE, MotionEvent.TOOL_TYPE_MOUSE, listOf(at))
        pointer(MotionEvent.ACTION_DOWN, finger, listOf(at))
        if (modifier == 0) {
            pointer(MotionEvent.ACTION_UP, finger, listOf(at))
        } else {
            // With Ctrl or Shift, scrcpy adds a mirrored second finger for zooming.
            val other = Offset(1280 - at.x, 800 - at.y)
            pointer(MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT), finger, listOf(at, other))
            pointer(MotionEvent.ACTION_POINTER_UP, finger, listOf(at, other))
            pointer(MotionEvent.ACTION_UP, finger, listOf(other))
        }
        ui.waitForIdle()
    }

    protected companion object {
        const val SCRCPY = -1
        const val CTRL = KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON
        const val ALT = KeyEvent.META_ALT_ON or KeyEvent.META_ALT_LEFT_ON
        const val SHIFT = KeyEvent.META_SHIFT_ON or KeyEvent.META_SHIFT_LEFT_ON
    }
}
