package com.rustyfiles.android.data

import java.text.DateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale

object Format {
    /** 1.2 MB style, base 1000 as Android and iOS show sizes. */
    fun size(bytes: Long): String {
        if (bytes < 1000) return "$bytes B"
        val units = arrayOf("KB", "MB", "GB", "TB", "PB")
        var v = bytes.toDouble()
        var u = -1
        while (v >= 1000 && u < units.size - 1) {
            v /= 1000
            u++
        }
        return if (v >= 100) String.format(Locale.getDefault(), "%.0f %s", v, units[u])
        else String.format(Locale.getDefault(), "%.1f %s", v, units[u])
    }

    fun speed(bps: Long): String = size(bps) + "/s"

    /** "Today 14:02", "Yesterday", or a short date. */
    fun date(ms: Long): String {
        if (ms <= 0) return ""
        val now = Calendar.getInstance()
        val then = Calendar.getInstance().apply { timeInMillis = ms }
        val time = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(ms))
        return when {
            sameDay(now, then) -> "Today $time"
            sameDay(now.apply { add(Calendar.DAY_OF_YEAR, -1) }, then) -> "Yesterday $time"
            else -> DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(ms))
        }
    }

    private fun sameDay(a: Calendar, b: Calendar) =
        a.get(Calendar.YEAR) == b.get(Calendar.YEAR) && a.get(Calendar.DAY_OF_YEAR) == b.get(Calendar.DAY_OF_YEAR)

    fun items(n: Int): String = if (n == 1) "1 item" else "$n items"
}
