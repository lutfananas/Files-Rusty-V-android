package dev.nexus.desktop

import android.app.AppOpsManager
import android.content.Context
import android.os.Process
import android.view.InputDevice
import android.view.KeyCharacterMap
import android.view.KeyEvent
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

    protected companion object {
        const val CTRL = KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON
        const val ALT = KeyEvent.META_ALT_ON or KeyEvent.META_ALT_LEFT_ON
        const val SHIFT = KeyEvent.META_SHIFT_ON or KeyEvent.META_SHIFT_LEFT_ON
    }
}
