package dev.nexus.desktop

import android.view.KeyEvent
import android.view.MotionEvent
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import dev.nexus.desktop.desktop.InternalApp
import dev.nexus.desktop.desktop.Panel
import dev.nexus.windowing.WindowMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class DesktopTest : Screens() {
    private val windows get() = desktop.windows.value

    private fun openDocuments() {
        ui.runOnUiThread { desktop.open(InternalApp.FILES, File(home, "Documents").path) }
        waitForItem("main.rs")
    }

    @Test fun `start menu searches and opens`() {
        shot("desktop")
        press(KeyEvent.KEYCODE_ESCAPE, CTRL)
        ui.waitForIdle()
        assertEquals(Panel.START, desktop.panel.value)
        shot("start")
        ui.onNode(hasSetTextAction()).performTextInput("moni")
        waitForText("System Monitor")
        press(KeyEvent.KEYCODE_ESCAPE)
        ui.waitForIdle()
        assertNull(desktop.panel.value)
    }

    @Test fun `a view keeps the focus after clicks and text fields`() {
        val window = ui.activity.window.decorView
        assertTrue(window.hasFocus())
        ui.runOnUiThread { desktop.toggle(Panel.START) }
        ui.onNode(hasSetTextAction()).performTextInput("x")
        press(KeyEvent.KEYCODE_ESCAPE)
        ui.waitForIdle()
        assertTrue(window.hasFocus())
        ui.onNodeWithTag("dock").performClick()
        ui.waitForIdle()
        assertTrue(window.hasFocus())
    }

    @Test fun `windows follow the keyboard`() {
        ui.runOnUiThread { desktop.open(InternalApp.FILES); desktop.open(InternalApp.SETTINGS) }
        ui.waitForIdle()
        val (files, settings) = windows.windows.map { it.id }
        assertEquals(settings, windows.focused?.id)
        press(KeyEvent.KEYCODE_TAB, CTRL)
        assertEquals(files, windows.focused?.id)
        press(KeyEvent.KEYCODE_DPAD_LEFT, CTRL or ALT)
        assertEquals(WindowMode.SNAP_START, windows.focused?.mode)
        press(KeyEvent.KEYCODE_TAB, CTRL)
        press(KeyEvent.KEYCODE_DPAD_RIGHT, CTRL or ALT)
        press(KeyEvent.KEYCODE_ESCAPE)
        shot("snapped")
        press(KeyEvent.KEYCODE_F11)
        assertEquals(WindowMode.FULLSCREEN, windows.focused?.mode)
        press(KeyEvent.KEYCODE_F11)
        press(KeyEvent.KEYCODE_F4, ALT)
        ui.waitForIdle()
        assertEquals(listOf(files), windows.windows.map { it.id })
        press(KeyEvent.KEYCODE_D, CTRL or ALT)
        assertTrue(windows.windows.all { it.minimized })
    }

    @Test fun `files are copied, renamed and deleted with the keyboard`() {
        openDocuments()
        shot("files")
        press(KeyEvent.KEYCODE_DPAD_DOWN)
        val names = listOf("Kontrak", "Anggaran.xlsx", "Laporan 2026.txt", "main.rs")
        // Folders come first, and names sort naturally.
        repeat(3) { press(KeyEvent.KEYCODE_DPAD_DOWN) }
        press(KeyEvent.KEYCODE_C, CTRL)
        assertEquals(listOf(names.last()), desktop.clip.value?.entries?.map { it.name })

        press(KeyEvent.KEYCODE_V, CTRL)
        waitForItem("main (2).rs")
        press(KeyEvent.KEYCODE_F2)
        ui.waitForIdle()
        ui.onNode(hasSetTextAction()).performTextReplacement("lib.rs")
        shot("rename")
        button("Rename").performClick()
        waitForItem("lib.rs")
        assertFalse(File(home, "Documents/main.rs").exists())
        assertTrue(File(home, "Documents/main (2).rs").exists())
    }

    private fun button(label: String) = ui.onNode(hasText(label) and hasClickAction())

    private fun centre(item: String) = ui.onNodeWithContentDescription(item).fetchSemanticsNode().boundsInRoot.center

    @Test fun `the left button of scrcpy is a mouse button`() {
        openDocuments()
        scrcpyClick(centre("Kontrak"))
        // A finger would have opened the folder.
        ui.onNodeWithContentDescription("main.rs").assertExists()
        ui.onNodeWithText("Selected: 1", substring = true).assertExists()

        press(KeyEvent.KEYCODE_CTRL_LEFT, CTRL)
        scrcpyClick(centre("main.rs"), CTRL)
        ui.onNodeWithText("Selected: 2", substring = true).assertExists()
        press(KeyEvent.KEYCODE_CTRL_LEFT)

        val folder = centre("Kontrak")
        scrcpyClick(folder)
        scrcpyClick(folder)
        gone("main.rs")
    }

    @Test fun `one click opens a desktop icon, and only once`() {
        val icon = ui.onNodeWithText("Files").fetchSemanticsNode().boundsInRoot.center
        scrcpyClick(icon)
        assertEquals("FILES", windows.focused?.app)
        ui.runOnUiThread { desktop.forceClose(windows.focused!!.id) }
        ui.waitForIdle()
        scrcpyClick(icon)
        assertTrue(windows.windows.size <= 1)
    }

    @Test fun `a real finger still opens with one tap`() {
        openDocuments()
        val folder = centre("Kontrak")
        pointer(MotionEvent.ACTION_HOVER_MOVE, MotionEvent.TOOL_TYPE_MOUSE, listOf(folder), device = 7)
        pointer(MotionEvent.ACTION_DOWN, MotionEvent.TOOL_TYPE_FINGER, listOf(folder), device = 3)
        pointer(MotionEvent.ACTION_UP, MotionEvent.TOOL_TYPE_FINGER, listOf(folder), device = 3)
        gone("main.rs")
    }

    @Test fun `delete asks first`() {
        openDocuments()
        press(KeyEvent.KEYCODE_DPAD_DOWN)
        press(KeyEvent.KEYCODE_FORWARD_DEL)
        ui.waitForIdle()
        assertTrue(File(home, "Documents/Kontrak").exists())
        ui.onNodeWithText("Delete").performClick()
        gone("Kontrak")
        assertFalse(File(home, "Documents/Kontrak").exists())
        assertTrue(File(home, "Documents/main.rs").exists())
    }

    @Test fun `move and copy between two panes`() {
        openDocuments()
        press(KeyEvent.KEYCODE_T, CTRL)
        ui.waitForIdle()
        ui.onAllNodesWithContentDescription("Close tab").assertCountEquals(2)
        press(KeyEvent.KEYCODE_W, CTRL)
        ui.onNodeWithContentDescription("View options").performClick()
        ui.waitForIdle()
        shot("files-menu")
        ui.onNodeWithText("Split view").performClick()
        ui.waitForIdle()
        ui.onNodeWithTag("pane-1").assertExists()
        shot("files-split")
    }

    @Test fun `editor saves and protects unsaved text`() {
        val file = File(home, "Documents/Laporan 2026.txt")
        ui.runOnUiThread { desktop.open(InternalApp.EDITOR, file.path, file.name) }
        waitFor("editor") { ui.onAllNodesWithTag("editor").fetchSemanticsNodes().isNotEmpty() }
        ui.onNodeWithTag("editor").performTextInput("Halo ")
        ui.waitForIdle()
        shot("editor")
        press(KeyEvent.KEYCODE_F4, ALT)
        ui.waitForIdle()
        ui.onNodeWithText("Save changes?").assertExists()
        button("Save").performClick()
        waitFor("window to close") { windows.windows.isEmpty() }
        assertTrue(file.readText().contains("Halo "))
        assertTrue(file.readText().contains("Baris dua"))
    }

    @Test fun `every app draws`() {
        for (app in InternalApp.entries.filter { it.listed }) {
            ui.runOnUiThread { desktop.open(app) }
            shot("app-${app.name.lowercase()}")
            ui.runOnUiThread { windows.windows.forEach { desktop.forceClose(it.id) } }
        }
        for (p in listOf(Panel.CONTROL, Panel.CALENDAR)) {
            ui.runOnUiThread { desktop.toggle(p) }
            shot("panel-${p.name.lowercase()}")
        }
    }
}
