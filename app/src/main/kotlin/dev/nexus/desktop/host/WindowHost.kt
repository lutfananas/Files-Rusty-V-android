package dev.nexus.desktop.host

import android.app.ActivityOptions
import android.app.PendingIntent
import android.content.Context
import android.graphics.Point
import android.hardware.display.VirtualDisplay
import android.os.Binder
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.InputEvent
import android.view.MotionEvent
import android.view.Surface
import kotlin.system.exitProcess

/** The process behind the windows of other apps. NEXUS receives it through [WindowHostProvider]. */
class WindowHost(private val context: Context) : IWindowHost.Stub() {
    private class Window(val display: VirtualDisplay, var width: Int, var height: Int, val opened: Long = SystemClock.uptimeMillis()) {
        /** App in front as last reported; empty until the first one appears. */
        var front = ""

        /** Size of the app's side of the display during the current gesture. */
        var logical = Point(width, height)
    }

    private val system = ShellSystem(context)
    private val handler = Handler(Looper.getMainLooper())
    private val windows = mutableMapOf<Int, Window>()
    private val apk = System.getProperty("java.class.path").orEmpty()
    private val app = context.packageManager.getPackageUid(PACKAGE, 0)
    private var client: IWindowHostClient? = null
    private var alone = SystemClock.uptimeMillis()

    fun start() = search()

    /** NEXUS cannot look for this process, so this process waits until NEXUS runs. */
    private fun search() {
        val waited = SystemClock.uptimeMillis() - alone
        if (waited > PATIENCE) exitProcess(0)
        if (system.isRunning(app)) {
            val answer = system.callProvider(WindowHostProvider.AUTHORITY, WindowHostProvider.ATTACH, Bundle().apply { putBinder(WindowHostProvider.HOST, this@WindowHost) })
            Log.i(WindowHostMain.TAG, "Offered to NEXUS: ${answer?.getBoolean(WindowHostProvider.ACCEPTED)}")
            // NEXUS already has a host, or this one is older than the installed app.
            if (answer?.getBoolean(WindowHostProvider.ACCEPTED) != true) exitProcess(0)
        } else {
            handler.postDelayed(::search, if (waited < 60_000) 500 else 3_000)
        }
    }

    override fun apk(): String = guarded { apk }

    override fun attach(client: IWindowHostClient) = guarded {
        this.client = client
        client.asBinder().linkToDeath({ handler.post(::clientDied) }, 0)
        handler.post(watch)
        Unit
    }

    private fun clientDied() {
        synchronized(windows) {
            client = null
            windows.values.forEach { it.display.release() }
            windows.clear()
        }
        alone = SystemClock.uptimeMillis()
        search()
    }

    override fun open(app: PendingIntent, surface: Surface, width: Int, height: Int, dpi: Int, keyboardOnPhone: Boolean): Int = guarded {
        val display = system.createDisplay(DISPLAY_NAME, width, height, dpi, surface)
        val id = display.display.displayId
        try {
            system.setKeyboard(id, keyboardOnPhone)
            start(app, id)
        } catch (e: Exception) {
            display.release()
            throw e
        }
        windows[id] = Window(display, width, height)
        id
    }

    override fun launch(display: Int, app: PendingIntent) = guarded { start(app, display) }

    private fun start(app: PendingIntent, display: Int) {
        val options = ActivityOptions.makeBasic().setLaunchDisplayId(display)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            @Suppress("DEPRECATION")
            options.setPendingIntentBackgroundActivityStartMode(ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED)
        }
        // The window is drawn by NEXUS; the app fills its display.
        app.send(context, 0, null, null, null, null, options.toBundle().apply { putInt("android.activity.windowingMode", 1) })
    }

    override fun setSurface(display: Int, surface: Surface?) = guarded { windows[display]?.display?.surface = surface }

    override fun resize(display: Int, width: Int, height: Int, dpi: Int) = guarded {
        val w = windows[display] ?: return@guarded
        w.width = width
        w.height = height
        w.display.resize(width, height, dpi)
    }

    override fun close(display: Int) = guarded { windows.remove(display)?.display?.release() ?: Unit }

    override fun input(display: Int, event: InputEvent) = guarded {
        val w = windows[display] ?: return@guarded
        if (event !is MotionEvent) return@guarded system.inject(event, display)
        val action = event.actionMasked
        if (action != MotionEvent.ACTION_MOVE && action != MotionEvent.ACTION_UP) w.logical = system.logicalSize(w.display)
        val e = event.toLogical(w)
        val button = event.buttonState
        if (action == MotionEvent.ACTION_DOWN && button != 0) {
            // A mouse button is reported twice: as a touch, and by name.
            system.inject(e, display)
            val press = MotionEvent.obtain(e).apply { this.action = MotionEvent.ACTION_BUTTON_PRESS }
            system.setActionButton(press, button)
            system.inject(press, display)
        } else {
            system.inject(e, display)
        }
    }

    /** An upright app on a wide display is scaled to fit and centred. */
    private fun MotionEvent.toLogical(w: Window): MotionEvent {
        val size = w.logical
        if (size.x == w.width && size.y == w.height || size.x == 0 || size.y == 0) return this
        val scale = minOf(w.width / size.x.toFloat(), w.height / size.y.toFloat())
        val left = (w.width - size.x * scale) / 2
        val top = (w.height - size.y * scale) / 2
        val properties = Array(pointerCount) { i -> MotionEvent.PointerProperties().also { getPointerProperties(i, it) } }
        val coords = Array(pointerCount) { i ->
            MotionEvent.PointerCoords().also {
                getPointerCoords(i, it)
                it.x = (it.x - left) / scale
                it.y = (it.y - top) / scale
            }
        }
        return MotionEvent.obtain(downTime, eventTime, action, pointerCount, properties, coords, metaState, buttonState, xPrecision, yPrecision, deviceId, edgeFlags, source, flags)
    }

    /** Android tells nobody when the last activity of a display ends, so this looks once a second. */
    private val watch = object : Runnable {
        override fun run() {
            val to = client ?: return
            val changed = synchronized(windows) {
                if (windows.isEmpty()) return@synchronized emptyMap()
                val front = system.frontApps()
                val now = SystemClock.uptimeMillis()
                windows.mapNotNull { (id, w) ->
                    val app = front[id]
                    // An app that is still starting has no task yet.
                    if (app == null && w.front.isEmpty() && now - w.opened < 10_000 || app == w.front) return@mapNotNull null
                    w.front = app.orEmpty()
                    id to app
                }.toMap()
            }
            changed.forEach { (id, app) -> to.onAppChanged(id, app) }
            handler.postDelayed(this, 700)
        }
    }

    /** Only NEXUS may use this, and it must learn why something failed. */
    private inline fun <T> guarded(block: () -> T): T {
        if (Binder.getCallingUid() != app) throw SecurityException("Not NEXUS")
        return synchronized(windows) {
            try {
                block()
            } catch (e: Exception) {
                Log.w(WindowHostMain.TAG, "Refused", e)
                // Other types do not cross the process border.
                throw if (e is SecurityException) e else IllegalStateException(e.toString())
            }
        }
    }

    companion object {
        const val DISPLAY_NAME = "NEXUS window"
        private const val PACKAGE = "dev.nexus.desktop"
        private const val PATIENCE = 30 * 60_000L
    }
}
