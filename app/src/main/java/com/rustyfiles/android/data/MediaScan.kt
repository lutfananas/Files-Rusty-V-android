package com.rustyfiles.android.data

import android.content.Context
import android.media.MediaScannerConnection
import java.io.File

/** New files (received, extracted) are told to the media store so Gallery and Recents see them. */
object MediaScan {
    fun scan(context: Context, paths: List<String>) {
        val files = paths.flatMap { p ->
            val f = File(p)
            if (f.isDirectory) f.walkTopDown().filter { it.isFile }.take(2000).map { it.absolutePath }.toList() else listOf(p)
        }
        if (files.isNotEmpty()) MediaScannerConnection.scanFile(context, files.toTypedArray(), null, null)
    }
}
