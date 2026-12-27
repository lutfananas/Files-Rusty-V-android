package dev.nexus.desktop

import android.content.Intent
import android.content.pm.ActivityInfo
import android.graphics.Color
import android.os.Bundle
import android.view.Display
import android.view.KeyEvent
import android.view.KeyboardShortcutGroup
import android.view.KeyboardShortcutInfo
import android.view.Menu
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.addCallback
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import dev.nexus.desktop.data.Orientation
import dev.nexus.desktop.desktop.DesktopRoot
import dev.nexus.desktop.desktop.shortcutHelp
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/** The desktop. The same activity runs on the phone screen, on a cast display and on the display scrcpy creates for a Mac. */
class DesktopActivity : ComponentActivity() {
    private val desktop get() = container.desktop

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val bars = SystemBarStyle.dark(Color.TRANSPARENT)
        enableEdgeToEdge(bars, bars)
        setContent { DesktopRoot(container) }
        onBackPressedDispatcher.addCallback(this) {
            if (!desktop.back() && !desktop.isHomeApp()) moveTaskToBack(true)
        }
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                container.settings.state.filterNotNull().map { it.orientation }.distinctUntilChanged().collect(::applyOrientation)
            }
        }
    }

    private fun applyOrientation(o: Orientation) {
        // Other displays have a fixed orientation; a request would only letterbox the desktop.
        requestedOrientation = if (o == Orientation.LANDSCAPE && displayId == Display.DEFAULT_DISPLAY) {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        } else {
            ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        }
    }

    private val displayId get() = display?.displayId ?: Display.DEFAULT_DISPLAY

    override fun onResume() {
        super.onResume()
        desktop.attach(this)
    }

    override fun onDestroy() {
        desktop.detach(this)
        super.onDestroy()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus) return
        // The taskbar shows time, network and battery, so the status bar would repeat them.
        WindowCompat.getInsetsController(window, window.decorView).run {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            hide(WindowInsetsCompat.Type.systemBars())
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        // Home button or Meta key while the desktop is already in front.
        if (intent.hasCategory(Intent.CATEGORY_HOME) && lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) desktop.onHome()
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean = desktop.onKey(event) || super.dispatchKeyEvent(event)

    override fun onProvideKeyboardShortcuts(data: MutableList<KeyboardShortcutGroup>, menu: Menu?, deviceId: Int) {
        data += KeyboardShortcutGroup(
            getString(R.string.app_name),
            shortcutHelp.map { (label, key, modifiers) -> KeyboardShortcutInfo(getString(label), key, modifiers) },
        )
    }
}
