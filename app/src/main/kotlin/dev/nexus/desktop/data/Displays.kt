package dev.nexus.desktop.data

import android.content.Context
import android.content.pm.PackageManager
import android.hardware.display.DisplayManager
import android.os.Handler
import android.os.Looper
import android.view.Display
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.stateIn

data class DisplayEntry(
    val id: Int,
    val name: String,
    val width: Int,
    val height: Int,
    val dpi: Int,
    val refreshRate: Float,
    /** Android offers this display to apps for content of their own, so it is not a pure mirror. */
    val extended: Boolean,
) {
    val builtIn get() = id == Display.DEFAULT_DISPLAY
}

class DisplaysRepository(context: Context, scope: CoroutineScope) {
    private val manager = context.getSystemService(DisplayManager::class.java)

    /** The system declares support for floating windows of ordinary apps. */
    val freeform = context.packageManager.hasSystemFeature(PackageManager.FEATURE_FREEFORM_WINDOW_MANAGEMENT)
    val secondaryActivities =
        context.packageManager.hasSystemFeature(PackageManager.FEATURE_ACTIVITIES_ON_SECONDARY_DISPLAYS)

    val displays: StateFlow<List<DisplayEntry>> = callbackFlow {
        fun send() {
            trySend(read())
        }
        val listener = object : DisplayManager.DisplayListener {
            override fun onDisplayAdded(id: Int) = send()
            override fun onDisplayRemoved(id: Int) = send()
            override fun onDisplayChanged(id: Int) = send()
        }
        manager.registerDisplayListener(listener, Handler(Looper.getMainLooper()))
        send()
        awaitClose { manager.unregisterDisplayListener(listener) }
    }.stateIn(scope, SharingStarted.WhileSubscribed(2_000), emptyList())

    @Suppress("DEPRECATION") // The replacement needs a window on each display; only the size is of interest here.
    private fun read() = manager.displays.map { d ->
        val m = android.util.DisplayMetrics().also(d::getRealMetrics)
        DisplayEntry(
            id = d.displayId,
            name = d.name,
            width = m.widthPixels,
            height = m.heightPixels,
            dpi = m.densityDpi,
            refreshRate = d.refreshRate,
            extended = d.flags and Display.FLAG_PRESENTATION != 0 && d.flags and Display.FLAG_PRIVATE == 0,
        )
    }
}
