package com.rustyfiles.android.ui.browse

import com.rustyfiles.android.SHARE_NAME
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.IosShare
import androidx.compose.material.icons.automirrored.rounded.OpenInNew
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import com.rustyfiles.android.data.FileKind
import com.rustyfiles.android.data.FileRepository
import com.rustyfiles.android.data.Format
import com.rustyfiles.android.ui.LocalAppActions
import com.rustyfiles.android.ui.components.BarButton
import com.rustyfiles.android.ui.components.BarIcon
import com.rustyfiles.android.ui.components.FileIcon
import com.rustyfiles.android.ui.components.NavBar
import com.rustyfiles.android.ui.components.PillButton
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

/** How much of a text file Quick Look reads. */
private const val TEXT_PREVIEW_BYTES = 512 * 1024

/**
 * Quick Look (rustyfiles' preview on Space): pictures with pinch-zoom, text and code, and for everything else the file's
 * card with Open With. Full screen, over every tab.
 */
@Composable
fun PreviewScreen(file: File, onClose: () -> Unit) {
    val ctx = LocalContext.current
    val actions = LocalAppActions.current
    val c = Ios.colors
    val kind = FileKind.of(file.name)
    BackHandler { onClose() }
    Column(Modifier.fillMaxSize().background(if (kind == FileKind.Image) androidx.compose.ui.graphics.Color.Black else c.background)) {
        NavBar(
            title = file.name,
            collapsed = true,
            leading = { BarButton("Done", bold = true) { onClose() } },
            trailing = { BarIcon(Icons.Rounded.Info, "Info") { actions.info(file) } },
        )
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when {
                kind == FileKind.Image && file.extension.lowercase() != "svg" -> ZoomableImage(file)
                kind == FileKind.Text || kind == FileKind.Code || file.length() == 0L -> TextPreview(file)
                else -> FileCard(file)
            }
        }
        Column(Modifier.fillMaxWidth().background(c.bar)) {
            HorizontalDivider(thickness = 0.5.dp, color = c.separator)
            Row(Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.navigationBars).height(50.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f), contentAlignment = Alignment.Center) { BarIcon(Icons.Rounded.IosShare, "Share") { Opener.share(ctx, listOf(file)) } }
                Box(Modifier.weight(1f), contentAlignment = Alignment.Center) { BarIcon(Icons.Rounded.Wifi, "Send with $SHARE_NAME") { actions.sendWithFerry(listOf(file.absolutePath)) } }
                Box(Modifier.weight(1f), contentAlignment = Alignment.Center) { BarIcon(Icons.AutoMirrored.Rounded.OpenInNew, "Open with") { Opener.open(ctx, file) } }
            }
        }
    }
}

@Composable
private fun ZoomableImage(file: File) {
    var scale by remember { mutableFloatStateOf(1f) }
    var offset by remember { mutableStateOf(Offset.Zero) }
    val state = rememberTransformableState { zoom, pan, _ ->
        scale = (scale * zoom).coerceIn(1f, 8f)
        offset = if (scale == 1f) Offset.Zero else offset + pan
    }
    AsyncImage(
        model = file,
        contentDescription = file.name,
        contentScale = ContentScale.Fit,
        modifier = Modifier.fillMaxSize()
            .pointerInput(Unit) { detectTapGestures(onDoubleTap = { if (scale > 1f) { scale = 1f; offset = Offset.Zero } else scale = 2.5f }) }
            .transformable(state)
            .graphicsLayer(scaleX = scale, scaleY = scale, translationX = offset.x, translationY = offset.y),
    )
}

@Composable
private fun TextPreview(file: File) {
    val c = Ios.colors
    var text by remember(file) { mutableStateOf<String?>(null) }
    LaunchedEffect(file) {
        text = withContext(Dispatchers.IO) {
            runCatching {
                file.inputStream().use { input ->
                    val buf = ByteArray(TEXT_PREVIEW_BYTES)
                    var n = 0
                    while (n < buf.size) {
                        val r = input.read(buf, n, buf.size - n)
                        if (r < 0) break
                        n += r
                    }
                    val s = String(buf, 0, n, Charsets.UTF_8)
                    if (file.length() > n) "$s\n\n… (${Format.size(file.length() - n)} more)" else s
                }
            }.getOrElse { "Can't read this file: ${it.message}" }
        }
    }
    if (text == null) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = c.tint, strokeWidth = 2.dp) }
        return
    }
    SelectionContainer {
        Text(
            text!!.ifEmpty { "(empty)" },
            style = IosType.footnote.copy(fontFamily = FontFamily.Monospace, fontSize = 13.sp, lineHeight = 19.sp),
            color = c.label,
            modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState()).padding(16.dp),
        )
    }
}

@Composable
private fun FileCard(file: File) {
    val ctx = LocalContext.current
    val c = Ios.colors
    val item = com.rustyfiles.android.data.FileItem(file.name, file.absolutePath, false, file.length(), file.lastModified())
    Column(Modifier.fillMaxSize().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = androidx.compose.foundation.layout.Arrangement.Center) {
        FileIcon(item, 120.dp)
        Spacer(Modifier.height(20.dp))
        Text(file.name, style = IosType.title3, color = c.label, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
        Spacer(Modifier.height(4.dp))
        Text("${FileRepository.mimeOf(file.name)} · ${Format.size(file.length())}", style = IosType.subhead, color = c.secondaryLabel)
        Text(Format.date(file.lastModified()), style = IosType.subhead, color = c.secondaryLabel)
        Spacer(Modifier.height(28.dp))
        PillButton("Open With…", icon = Icons.AutoMirrored.Rounded.OpenInNew, modifier = Modifier.size(width = 240.dp, height = 50.dp)) { Opener.open(ctx, file) }
    }
}
