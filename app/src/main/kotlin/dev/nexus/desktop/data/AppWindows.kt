package dev.nexus.desktop.data

import android.app.PendingIntent
import android.os.RemoteException
import android.view.InputEvent
import android.view.Surface
import dev.nexus.desktop.host.IWindowHost
import dev.nexus.desktop.host.IWindowHostClient
import dev.nexus.desktop.host.WindowHostProvider
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Other apps inside NEXUS windows. Each window belongs to one display of the window host, and what
 * the app draws there arrives in a surface of the window.
 *
 * Main thread only. Calls that take time go to the host one after the other on [worker].
 */
class AppWindows(
    private val scope: CoroutineScope,
    private val root: RootTools,
    private val settings: SettingsStore,
    private val worker: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(1),
) {
    interface Listener {
        /** [packageName] is now in front in the window. */
        fun onAppChanged(window: Int, packageName: String)

        /** The app ended, or never appeared when [started] is false. */
        fun onAppClosed(window: Int, started: Boolean)
    }

    private data class Size(val width: Int, val height: Int, val dpi: Int)

    private class Session(val app: PendingIntent) {
        @Volatile var display: Int? = null
        var size: Size? = null
        var started = false
        var resizing: Job? = null
    }

    private val sessions = mutableMapOf<Int, Session>()
    private val connected = MutableStateFlow<IWindowHost?>(null)
    var listener: Listener? = null

    val available: StateFlow<Boolean> = connected.map { it != null }.stateIn(scope, SharingStarted.Eagerly, false)

    private val client = object : IWindowHostClient.Stub() {
        override fun onAppChanged(display: Int, packageName: String?) {
            scope.launch {
                val (window, session) = sessions.entries.find { it.value.display == display } ?: return@launch
                if (packageName == null) {
                    listener?.onAppClosed(window, session.started)
                } else {
                    session.started = true
                    listener?.onAppChanged(window, packageName)
                }
            }
        }
    }

    init {
        scope.launch {
            WindowHostProvider.host.collect { host ->
                if (host == null) {
                    connected.value = null
                    // Their displays are gone with the host.
                    sessions.keys.toList().forEach { listener?.onAppClosed(it, sessions[it]?.started == true) }
                } else {
                    call(host) {
                        attach(client)
                        connected.value = host
                    }
                }
            }
        }
    }

    /** Starts the host when root allows it. False: apps cannot be opened in windows now. */
    suspend fun ready(): Boolean {
        if (connected.value != null) return true
        if (!settings.current.rootMode) return false
        root.startWindowHost()
        return withTimeoutOrNull(8_000) { connected.first { it != null } } != null
    }

    fun register(window: Int, app: PendingIntent) {
        sessions[window] = Session(app)
    }

    /** Opens something else in a window that already shows an app. */
    fun launch(window: Int, app: PendingIntent) {
        val display = sessions[window]?.display ?: return
        call { launch(display, app) }
    }

    /** The window became visible. The first time, this starts the app. */
    fun show(window: Int, surface: Surface, width: Int, height: Int, dpi: Int, keyboardOnPhone: Boolean) {
        val s = sessions[window] ?: return
        val size = Size(width, height, dpi)
        val known = s.size
        s.size = size
        call {
            val display = s.display
            if (display == null) {
                val created = open(s.app, surface, width, height, dpi, keyboardOnPhone)
                s.display = created
                // The window may have been closed meanwhile.
                scope.launch { if (sessions[window] != s) call { close(created) } }
            } else {
                if (known != size) resize(display, width, height, dpi)
                setSurface(display, surface)
            }
        }
    }

    /** Keeps the app running without a picture; [done] runs once nothing draws into the surface any more. */
    fun hide(window: Int, done: () -> Unit) {
        val s = sessions[window]
        call(finally = done) { s?.display?.let { setSurface(it, null) } }
    }

    /** While the border is being dragged the picture is stretched; the app follows when it rests. */
    fun resize(window: Int, width: Int, height: Int, dpi: Int) {
        val s = sessions[window] ?: return
        val size = Size(width, height, dpi)
        s.resizing?.cancel()
        if (size == s.size) return
        s.resizing = scope.launch {
            delay(110)
            s.size = size
            call { s.display?.let { resize(it, width, height, dpi) } }
        }
    }

    fun send(window: Int, event: InputEvent) {
        val display = sessions[window]?.display ?: return
        try {
            connected.value?.input(display, event)
        } catch (_: RemoteException) {
            // The host just ended, which closes the window.
        }
    }

    fun close(window: Int) {
        val s = sessions.remove(window) ?: return
        s.resizing?.cancel()
        call { s.display?.let { close(it) } }
    }

    private fun call(host: IWindowHost? = connected.value, finally: () -> Unit = {}, block: IWindowHost.() -> Unit) {
        scope.launch(worker) {
            try {
                host?.block()
            } catch (_: RemoteException) {
            } catch (_: SecurityException) {
            } catch (_: IllegalStateException) {
                // Refused by the system. A window without an app is closed by the next look of the host.
            } finally {
                finally()
            }
        }
    }
}
