package dev.nexus.desktop.desktop

import android.text.format.DateFormat
import android.text.format.Formatter
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.delay
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

class Now(val time: String, val shortDate: String, val longDate: String, val date: LocalDate)

/** Current time, refreshed when the minute changes and only while visible. */
@Composable
fun rememberNow(): Now {
    val context = LocalContext.current
    val now by produceState(LocalDateTime.now()) {
        while (true) {
            val t = LocalTime.now()
            delay(60_000L - (t.second * 1000L + t.nano / 1_000_000) + 20)
            value = LocalDateTime.now()
        }
    }
    val locale = Locale.getDefault()
    val time = DateTimeFormatter.ofPattern(if (DateFormat.is24HourFormat(context)) "HH:mm" else "h:mm a", locale)
    return Now(
        time = now.format(time),
        shortDate = now.format(pattern("EEE d MMM")),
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
