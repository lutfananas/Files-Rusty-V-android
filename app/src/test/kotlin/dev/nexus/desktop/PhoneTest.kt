package dev.nexus.desktop

import android.view.KeyEvent
import dev.nexus.desktop.desktop.InternalApp
import org.junit.Assert.assertTrue
import org.junit.Test
import org.robolectric.annotation.Config
import java.io.File

/** The same desktop on the phone's own screen, in Indonesian. */
@Config(qualifiers = "in-w411dp-h914dp-xhdpi")
class PhoneTest : Screens() {
    @Test fun `windows fit a narrow screen`() {
        ui.runOnUiThread { desktop.open(InternalApp.FILES, File(home, "Documents").path) }
        waitForItem("main.rs")
        val space = desktop.windows.value.workspace
        assertTrue(desktop.windows.value.windows.all { it.bounds.width <= space.width && it.bounds.height <= space.height })
        shot("phone-files")
        ui.runOnUiThread { desktop.open(InternalApp.CONNECT) }
        shot("phone-connect")
        press(KeyEvent.KEYCODE_ESCAPE, CTRL)
        shot("phone-start")
    }
}
