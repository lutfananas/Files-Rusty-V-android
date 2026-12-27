package dev.nexus.desktop.desktop

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.text.format.DateFormat
import android.text.format.Formatter
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LifecycleStartEffect
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

class Now(
    val time: String,
    /** Without AM or PM, for narrow places. */
    val clock: String,
    val longDate: String,
    val date: LocalDate,
)

/**
 * Current time, only while visible. Android's own minute broadcast also arrives right after the
 * phone wakes up and when the clock is changed; a timer would stand still during sleep.
 */
@Composable
fun rememberNow(): Now {
    val context = LocalContext.current
    var now by remember { mutableStateOf(LocalDateTime.now()) }
    LifecycleStartEffect(Unit) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                now = LocalDateTime.now()
            }
        }
        val events = IntentFilter(Intent.ACTION_TIME_TICK)
        events.addAction(Intent.ACTION_TIME_CHANGED)
        events.addAction(Intent.ACTION_TIMEZONE_CHANGED)
        context.registerReceiver(receiver, events)
        now = LocalDateTime.now()
        onStopOrDispose { context.unregisterReceiver(receiver) }
    }
    val locale = Locale.getDefault()
    val time = DateTimeFormatter.ofPattern(if (DateFormat.is24HourFormat(context)) "HH:mm" else "h:mm a", locale)
    return Now(
        time = now.format(time),
        clock = now.format(DateTimeFormatter.ofPattern(if (DateFormat.is24HourFormat(context)) "HH:mm" else "h:mm", locale)),
        longDate = now.format(pattern("EEEE d MMMM")),
        date = now.toLocalDate(),
    )
}

private fun pattern(skeleton: String) =
    DateTimeFormatter.ofPattern(DateFormat.getBestDateTimePattern(Locale.getDefault(), skeleton), Locale.getDefault())

@Composable
fun bytes(n: Long): String = Formatter.formatShortFileSize(LocalContext.current, n)

fun dateTime(ms: Long): String =
    if (ms <= 0) "" else DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT)
        .format(Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()))
