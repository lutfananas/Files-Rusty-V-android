package dev.nexus.desktop

import android.annotation.SuppressLint
import android.content.Intent
import android.content.pm.ActivityInfo
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.view.Display
import android.view.KeyEvent
import android.view.KeyboardShortcutGroup
import android.view.KeyboardShortcutInfo
import android.view.Menu
import android.view.MotionEvent
import android.view.View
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
import dev.nexus.desktop.desktop.displayId
import dev.nexus.desktop.desktop.shortcutHelp
import dev.nexus.desktop.ui.ScrcpyMouse
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/** The desktop. The same activity runs on the phone screen, on a cast display and on the display scrcpy creates for a Mac. */
class DesktopActivity : ComponentActivity() {
    private val desktop get() = container.desktop
    private val mouse = ScrcpyMouse()
    private var modifiers = 0
    private var askedForScreen = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val bars = SystemBarStyle.dark(Color.TRANSPARENT)
        enableEdgeToEdge(bars, bars)
        setContent { DesktopRoot(container) }
        keepKeyboardFocus()
        onBackPressedDispatcher.addCallback(this) {
            if (!desktop.back() && !desktop.isHomeApp()) moveTaskToBack(true)
        }
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                container.settings.state.filterNotNull().map { it.orientation }.distinctUntilChanged().collect(::applyOrientation)
            }
        }
    }

    /**
     * After a click nothing may hold the focus, and Android then uses up the next Enter or arrow key
     * just to give it to some view. The window content takes the focus whenever nothing else has it.
     */
    private fun keepKeyboardFocus() {
        val content = findViewById<View>(android.R.id.content)
        content.isFocusable = true
        content.isFocusableInTouchMode = true
        content.defaultFocusHighlightEnabled = false
        content.viewTreeObserver.addOnGlobalFocusChangeListener { _, focused -> if (focused == null) content.requestFocus() }
        content.requestFocus()
    }

    private fun applyOrientation(o: Orientation) {
        // Other displays have a fixed orientation; a request would only letterbox the desktop.
        requestedOrientation = if (o == Orientation.LANDSCAPE && displayId == Display.DEFAULT_DISPLAY) {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        } else {
            ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        }
    }

    override fun onResume() {
        super.onResume()
        desktop.attach(this)
        // A display in Android's desktop mode opens every app in a floating window. NEXUS is the
        // desktop there, so it asks once for the whole screen. The answer does not matter.
        if (!askedForScreen && isInMultiWindowMode && displayId != Display.DEFAULT_DISPLAY && Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            askedForScreen = true
            requestFullscreenMode(FULLSCREEN_MODE_REQUEST_ENTER, null)
        }
    }

    override fun onDestroy() {
        desktop.detach(this)
        super.onDestroy()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        // A key released in another window is never reported here.
        modifiers = 0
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

    // Lint takes this public Activity method for the restricted one of the AndroidX base class.
    @SuppressLint("RestrictedApi")
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        modifiers = event.metaState
        return desktop.onKey(event) || super.dispatchKeyEvent(event)
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val translated = mouse.translate(event, modifiers) ?: return true
        return super.dispatchTouchEvent(translated).also { if (translated !== event) translated.recycle() }
    }

    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
        mouse.observe(event)
        return super.dispatchGenericMotionEvent(event)
    }

    override fun onProvideKeyboardShortcuts(data: MutableList<KeyboardShortcutGroup>, menu: Menu?, deviceId: Int) {
        data += KeyboardShortcutGroup(
            getString(R.string.app_name),
            shortcutHelp.map { (label, key, modifiers) -> KeyboardShortcutInfo(getString(label), key, modifiers) },
        )
    }
}
