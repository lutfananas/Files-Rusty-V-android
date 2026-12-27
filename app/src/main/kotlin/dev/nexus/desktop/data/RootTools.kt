package dev.nexus.desktop.data

import android.content.ComponentName
import android.content.Context
import dev.nexus.desktop.host.WindowHostMain
import dev.nexus.desktop.data.RootShell.Companion.quote

/** The things only root can do, each with a single, explicit command. */
class RootTools(private val context: Context, private val shell: RootShell) {
    suspend fun available() = shell.available()

    suspend fun close() = shell.close()

    /** Starts the process that gives every app a window. `nexus-mac` does the same over adb. */
    suspend fun startWindowHost() {
        shell.run("CLASSPATH=${quote(context.applicationInfo.sourceDir)} setsid app_process / --nice-name=${WindowHostMain.PROCESS} ${WindowHostMain::class.java.name} </dev/null >/dev/null 2>&1 &")
    }

    suspend fun setWifi(on: Boolean) = shell.run("svc wifi ${if (on) "enable" else "disable"}").ok

    suspend fun setBluetooth(on: Boolean) = shell.run("svc bluetooth ${if (on) "enable" else "disable"}").ok

    /** Grants what the user would otherwise have to allow on several settings pages. */
    suspend fun grantPermissions(): Boolean {
        val pkg = quote(context.packageName)
        val listener = quote(ComponentName(context, NotificationListener::class.java).flattenToString())
        return shell.run(
            "appops set $pkg MANAGE_EXTERNAL_STORAGE allow && appops set $pkg WRITE_SETTINGS allow && " +
                "cmd notification allow_listener $listener",
        ).ok
    }

    /** Busy and total time over all cores since boot, or null when unreadable. */
    suspend fun cpuTimes(): CpuTimes? = shell.run("head -n 1 /proc/stat").takeIf { it.ok }?.let { CpuTimes.parse(it.output) }
}

data class CpuTimes(val busy: Long, val total: Long) {
    /** Load between two readings, 0..1. */
    fun since(earlier: CpuTimes): Float? {
        val span = total - earlier.total
        return if (span <= 0) null else ((busy - earlier.busy).toFloat() / span).coerceIn(0f, 1f)
    }

    companion object {
        /** Parses the "cpu" line of /proc/stat: user nice system idle iowait irq softirq steal … */
        fun parse(line: String): CpuTimes? {
            val parts = line.trim().split(Regex("\\s+"))
            val v = parts.drop(1).mapNotNull { it.toLongOrNull() }
            if (parts.firstOrNull() != "cpu" || v.size < 5) return null
            // Guest time is already part of user time.
            val total = v.take(8).sum()
            return CpuTimes(total - v[3] - v[4], total)
        }
    }
}
