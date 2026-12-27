package dev.nexus.desktop.data

import android.content.Context
import android.os.SystemClock
import java.io.File
import java.util.Date

/**
 * Writes the last crash to a file and detects crash loops. As a home app, NEXUS is restarted by the
 * system at once, so a window that crashes on restore would otherwise lock the user out.
 */
class CrashGuard(context: Context) {
    private val log = File(context.filesDir, "last-crash.txt")
    private val marks = File(context.filesDir, "crash-times")
    private val now = System.currentTimeMillis()

    private val recent = runCatching { marks.readLines().mapNotNull { it.toLongOrNull() } }.getOrDefault(emptyList())
        .filter { now - it in 0..WINDOW_MS }

    /** Start without restoring windows. */
    val safeMode = recent.size >= 2

    val lastCrash: String? get() = runCatching { log.readText() }.getOrNull()

    fun install() {
        val system = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, e ->
            runCatching {
                marks.writeText((recent + System.currentTimeMillis()).takeLast(5).joinToString("\n"))
                log.writeText("${Date()}\nuptime ${SystemClock.elapsedRealtime() / 1000} s, thread ${thread.name}\n\n${e.stackTraceToString().take(20_000)}")
            }
            system?.uncaughtException(thread, e)
        }
    }

    fun clear() {
        log.delete()
        marks.delete()
    }

    private companion object {
        const val WINDOW_MS = 60_000L
    }
}
