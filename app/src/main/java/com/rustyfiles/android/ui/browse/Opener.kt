package com.rustyfiles.android.ui.browse

import com.rustyfiles.android.SHARE_NAME
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import com.rustyfiles.android.data.FileRepository
import com.rustyfiles.android.data.Notice
import com.rustyfiles.android.data.Operations
import java.io.File

/** Opening a file in another app and sharing files, through the app's FileProvider (no file:// URIs leave the app). */
object Opener {
    fun uri(context: Context, f: File): Uri = FileProvider.getUriForFile(context, context.packageName + ".files", f)

    fun open(context: Context, f: File) {
        val mime = FileRepository.mimeOf(f.name)
        val u = uri(context, f)
        val i = Intent(Intent.ACTION_VIEW).setDataAndType(u, mime).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            context.startActivity(Intent.createChooser(i, "Open “${f.name}” with").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (e: ActivityNotFoundException) {
            Operations.notify(Notice("No app can open “${f.name}”.", isError = true))
        }
    }

    fun share(context: Context, files: List<File>) {
        val list = files.filter { it.isFile }
        if (list.isEmpty()) {
            Operations.notify(Notice("Folders can't be shared to other apps. Compress them or send them with $SHARE_NAME.", isError = true))
            return
        }
        val uris = ArrayList(list.map { uri(context, it) })
        val i = if (uris.size == 1) {
            Intent(Intent.ACTION_SEND).setType(FileRepository.mimeOf(list[0].name)).putExtra(Intent.EXTRA_STREAM, uris[0])
        } else {
            Intent(Intent.ACTION_SEND_MULTIPLE).setType("*/*").putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
        }
        i.clipData = ClipData.newRawUri(null, uris[0]).apply { uris.drop(1).forEach { addItem(ClipData.Item(it)) } }
        i.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        context.startActivity(Intent.createChooser(i, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}
