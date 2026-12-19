package com.rustyfiles.android.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Android
import androidx.compose.material.icons.rounded.Archive
import androidx.compose.material.icons.rounded.AudioFile
import androidx.compose.material.icons.rounded.Code
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.automirrored.rounded.InsertDriveFile
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Movie
import androidx.compose.material.icons.rounded.PictureAsPdf
import androidx.compose.material.icons.automirrored.rounded.TextSnippet
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.SubcomposeAsyncImage
import com.rustyfiles.android.data.FileItem
import com.rustyfiles.android.data.FileKind
import com.rustyfiles.android.ui.theme.Ios
import java.io.File

data class KindStyle(val icon: ImageVector, val color: Color)

@Composable
fun kindStyle(kind: FileKind): KindStyle {
    val c = Ios.colors
    return when (kind) {
        FileKind.Folder -> KindStyle(Icons.Rounded.Folder, c.folder)
        FileKind.Image -> KindStyle(Icons.Rounded.Image, c.teal)
        FileKind.Video -> KindStyle(Icons.Rounded.Movie, c.purple)
        FileKind.Audio -> KindStyle(Icons.Rounded.AudioFile, c.pink)
        FileKind.Document -> KindStyle(Icons.Rounded.Description, c.blue)
        FileKind.Pdf -> KindStyle(Icons.Rounded.PictureAsPdf, c.red)
        FileKind.Archive -> KindStyle(Icons.Rounded.Archive, c.tint)
        FileKind.Code -> KindStyle(Icons.Rounded.Code, c.indigo)
        FileKind.Apk -> KindStyle(Icons.Rounded.Android, c.green)
        FileKind.Text -> KindStyle(Icons.AutoMirrored.Rounded.TextSnippet, c.gray)
        FileKind.Other -> KindStyle(Icons.AutoMirrored.Rounded.InsertDriveFile, c.gray)
    }
}

/**
 * A file's icon: a thumbnail for pictures and videos on disk (decoded off the main thread by Coil), else a tinted symbol.
 * Folders are the big blue folder of iOS Files.
 */
@Composable
fun FileIcon(item: FileItem, size: Dp, thumbnails: Boolean = true, modifier: Modifier = Modifier) {
    val style = kindStyle(item.kind)
    val shape = RoundedCornerShape(size / 6)
    if (item.isDir) {
        Box(modifier.size(size), contentAlignment = Alignment.Center) {
            Icon(style.icon, null, tint = style.color, modifier = Modifier.size(size))
        }
        return
    }
    val fallback = @Composable {
        Box(Modifier.size(size).clip(shape).background(style.color.copy(alpha = 0.14f)), contentAlignment = Alignment.Center) {
            Icon(if (item.encrypted) Icons.Rounded.Lock else style.icon, null, tint = style.color, modifier = Modifier.size(size * 0.56f))
        }
    }
    if (thumbnails && (item.kind == FileKind.Image || item.kind == FileKind.Video)) {
        SubcomposeAsyncImage(
            model = File(item.path),
            contentDescription = null,
            contentScale = ContentScale.Crop,
            modifier = modifier.size(size).clip(shape),
            loading = { fallback() },
            error = { fallback() },
        )
    } else {
        Box(modifier) { fallback() }
    }
}
