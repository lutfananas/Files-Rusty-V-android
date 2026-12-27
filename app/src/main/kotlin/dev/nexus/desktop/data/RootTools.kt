package dev.nexus.desktop.data

import android.content.ComponentName
import android.content.Context
import dev.nexus.desktop.data.RootShell.Companion.quote

/** The things only root can do, each with a single, explicit command. */
class RootTools(private val context: Context, private val shell: RootShell) {
    suspend fun available() = shell.available()

    suspend fun close() = shell.close()

    /** Opens an app as a floating window; ordinary apps can only suggest this to the system. */
    suspend fun launchWindowed(component: ComponentName, display: Int): Boolean {
        val r = shell.run(
            "am start --display $display --windowingMode $FREEFORM -a android.intent.action.MAIN " +
                "-c android.intent.category.LAUNCHER -f 0x10200000 -n ${quote(component.flattenToString())}",
        )
        // `am` answers 0 even for some failures.
        return r.ok && !r.output.contains("Error")
    }

    suspend fun forceStop(packageName: String) = shell.run("am force-stop ${quote(packageName)}").ok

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

    /** Takes effect after a restart; [on] = false returns to the system default. */
    suspend fun setFreeform(on: Boolean): Boolean {
        val keys = listOf("enable_freeform_support", "force_resizable_activities")
        return shell.run(keys.joinToString(" && ") { if (on) "settings put global $it 1" else "settings delete global $it" }).ok
    }

    /** Busy and total time over all cores since boot, or null when unreadable. */
    suspend fun cpuTimes(): CpuTimes? = shell.run("head -n 1 /proc/stat").takeIf { it.ok }?.let { CpuTimes.parse(it.output) }

    private companion object {
        const val FREEFORM = 5
    }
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
