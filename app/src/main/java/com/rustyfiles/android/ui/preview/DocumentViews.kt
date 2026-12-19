package com.rustyfiles.android.ui.preview

import android.annotation.SuppressLint
import android.graphics.Bitmap
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.material.icons.automirrored.rounded.OpenInNew
import com.rustyfiles.android.data.OfficeDoc
import com.rustyfiles.android.data.OfficeException
import com.rustyfiles.android.data.OfficeHtml
import com.rustyfiles.android.ui.components.glass
import com.rustyfiles.android.ui.components.iosTap
import com.rustyfiles.android.ui.components.liquidGlass
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.Closeable
import java.io.File

@Composable
private fun Loading() {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = Ios.colors.tint, strokeWidth = 2.dp) }
}

// ---------------------------------------------------------------------------------------------------------------
// PDF

/** An open PDF. PdfRenderer allows one page open at a time, so every use goes through [lock]. */
private class Pdf(file: File) : Closeable {
    private val fd = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    private val renderer = try {
        PdfRenderer(fd)
    } catch (e: Exception) {
        fd.close()
        throw e
    }
    private val lock = Mutex()
    val count = renderer.pageCount

    /** Width over height of every page, read once. */
    suspend fun ratios(): FloatArray = lock.withLock {
        withContext(Dispatchers.IO) {
            FloatArray(count) { i -> renderer.openPage(i).use { p -> p.width.toFloat() / p.height.coerceAtLeast(1) } }
        }
    }

    suspend fun render(index: Int, width: Int): Bitmap = lock.withLock {
        withContext(Dispatchers.IO) {
            renderer.openPage(index).use { p ->
                val w = width.coerceIn(64, 2400)
                val h = (w.toFloat() * p.height / p.width.coerceAtLeast(1)).toInt().coerceIn(64, 3400)
                Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).also {
                    it.eraseColor(android.graphics.Color.WHITE)
                    p.render(it, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                }
            }
        }
    }

    override fun close() {
        runCatching { renderer.close() }
        runCatching { fd.close() }
    }
}

/**
 * A PDF as a column of pages, like Quick Look: scroll through it, pinch to zoom (pages are drawn again at the new size,
 * so text stays sharp), double-tap to zoom in or out.
 */
@Composable
fun PdfView(file: File, onOpen: (File) -> Unit) {
    val c = Ios.colors
    val opened = remember(file) {
        runCatching { Pdf(file) }.recoverCatching { e ->
            throw OfficeException(if (e is SecurityException) "This PDF is protected with a password." else "This PDF is damaged and can't be shown.")
        }
    }
    DisposableEffect(opened) { onDispose { opened.getOrNull()?.close() } }
    val pdf = opened.getOrElse {
        Unavailable(file, it.message ?: "This PDF can't be shown.", onOpen)
        return
    }
    var ratios by remember(pdf) { mutableStateOf<FloatArray?>(null) }
    LaunchedEffect(pdf) { ratios = runCatching { pdf.ratios() }.getOrElse { FloatArray(pdf.count) { 0.707f } } }
    val r = ratios ?: return Loading()
    if (pdf.count == 0) return Unavailable(file, "This PDF has no pages.", onOpen)

    var zoom by remember { mutableFloatStateOf(1f) }
    val list = rememberLazyListState()
    val page by remember { derivedStateOf { list.firstVisibleItemIndex + 1 } }
    val density = LocalDensity.current
    BoxWithConstraints(
        Modifier.fillMaxSize().background(if (c.dark) Color(0xFF1C1C1E) else Color(0xFFE5E5EA))
            .pointerInput(Unit) {
                // Two fingers: zoom. One finger is left to the scrolling.
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    do {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        if (event.changes.count { it.pressed } >= 2) {
                            val z = event.calculateZoom()
                            if (z != 1f) {
                                zoom = (zoom * z).coerceIn(1f, 4f)
                                event.changes.forEach { it.consume() }
                            }
                        }
                    } while (event.changes.any { it.pressed })
                }
            },
    ) {
        val viewport = maxWidth
        val pageWidth = (viewport - 24.dp) * zoom
        val px = with(density) { pageWidth.roundToPx() }
        // re-render in steps so a pinch doesn't redraw every page on every frame
        val bucket = (px / 360 + 1) * 360
        Box(Modifier.fillMaxSize().horizontalScroll(rememberScrollState(), enabled = zoom > 1f)) {
            LazyColumn(
                state = list,
                modifier = Modifier.width(pageWidth + 24.dp).fillMaxSize(),
                contentPadding = PaddingValues(12.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                itemsIndexed(List(pdf.count) { it }) { i, _ ->
                    var bmp by remember(i, bucket) { mutableStateOf<Bitmap?>(null) }
                    LaunchedEffect(i, bucket) { bmp = runCatching { pdf.render(i, bucket) }.getOrNull() }
                    DisposableEffect(i, bucket) { onDispose { bmp = null } }
                    Box(
                        Modifier.width(pageWidth).aspectRatio(r[i].coerceIn(0.1f, 10f))
                            .shadow(6.dp, RoundedCornerShape(3.dp)).background(Color.White)
                            .pointerInput(Unit) { detectTapGestures(onDoubleTap = { zoom = if (zoom > 1.2f) 1f else 2f }) },
                    ) {
                        bmp?.let { Image(it.asImageBitmap(), "Page ${i + 1}", contentScale = ContentScale.FillBounds, modifier = Modifier.fillMaxSize()) }
                    }
                }
            }
        }
        Text(
            "$page of ${pdf.count}",
            style = IosType.footnote.copy(fontWeight = FontWeight.SemiBold),
            color = c.label,
            modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = 14.dp).liquidGlass(CircleShape).padding(horizontal = 14.dp, vertical = 7.dp),
        )
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Word, Excel, PowerPoint and friends

/**
 * Office documents converted by [OfficeHtml] and shown in a WebView that runs no scripts, reads no files and loads
 * nothing from the network: the page is the converter's own escaped HTML. Workbooks get Numbers-style sheet tabs.
 */
@Composable
fun DocumentView(file: File, onOpen: (File) -> Unit) {
    val c = Ios.colors
    var result by remember(file, c.dark) { mutableStateOf<Result<OfficeDoc>?>(null) }
    LaunchedEffect(file, c.dark) {
        result = withContext(Dispatchers.Default) { runCatching { OfficeHtml.render(file, c.dark) } }
    }
    val r = result ?: return Loading()
    val doc = r.getOrElse { e ->
        Unavailable(file, (e as? OfficeException)?.message ?: if (e is OutOfMemoryError) "This document is too large to preview." else "This document can't be previewed.", onOpen)
        return
    }
    var sheet by remember(doc) { mutableIntStateOf(0) }
    Column(Modifier.fillMaxSize()) {
        Box(Modifier.weight(1f).fillMaxWidth()) {
            HtmlView(doc.pages[sheet.coerceIn(0, doc.pages.size - 1)].html, if (c.dark) Color(0xFF1C1C1E) else Color(0xFFE5E5EA))
        }
        if (doc.pages.size > 1) {
            Row(
                Modifier.fillMaxWidth().background(c.background).horizontalScroll(rememberScrollState()).padding(horizontal = 10.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                doc.pages.forEachIndexed { i, pg ->
                    val on = i == sheet
                    Box(
                        Modifier.height(34.dp).glass(CircleShape, tint = if (on) c.tint else Color.Unspecified).clip(CircleShape).iosTap({ sheet = i }).padding(horizontal = 16.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(pg.title, style = IosType.subhead.copy(fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal), color = if (on) Color.White else c.label, maxLines = 1)
                    }
                }
            }
        }
    }
}

@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun HtmlView(html: String, background: Color) {
    AndroidView(
        factory = { ctx ->
            WebView(ctx).apply {
                settings.javaScriptEnabled = false
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                settings.blockNetworkLoads = true
                settings.setSupportZoom(true)
                settings.builtInZoomControls = true
                settings.displayZoomControls = false
                settings.useWideViewPort = true
                settings.setGeolocationEnabled(false)
                webViewClient = object : WebViewClient() {
                    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true
                }
                setBackgroundColor(background.toArgb())
            }
        },
        update = { v ->
            v.setBackgroundColor(background.toArgb())
            if (v.tag != html) {
                v.tag = html
                v.loadDataWithBaseURL(null, html, "text/html", "utf-8", null)
            }
        },
        onRelease = { it.destroy() },
        modifier = Modifier.fillMaxSize(),
    )
}

// ---------------------------------------------------------------------------------------------------------------

/** The file's card with a reason and Open With, for what can't be shown here. */
@Composable
fun Unavailable(file: File, message: String?, onOpen: (File) -> Unit) {
    val c = Ios.colors
    val item = com.rustyfiles.android.data.FileItem(file.name, file.absolutePath, false, file.length(), file.lastModified())
    Column(Modifier.fillMaxSize().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
        com.rustyfiles.android.ui.components.FileIcon(item, 120.dp)
        androidx.compose.foundation.layout.Spacer(Modifier.height(20.dp))
        Text(file.name, style = IosType.title3, color = c.label, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
        androidx.compose.foundation.layout.Spacer(Modifier.height(4.dp))
        Text(
            "${com.rustyfiles.android.data.FileRepository.mimeOf(file.name)} · ${com.rustyfiles.android.data.Format.size(file.length())}",
            style = IosType.subhead, color = c.secondaryLabel,
        )
        Text(com.rustyfiles.android.data.Format.date(file.lastModified()), style = IosType.subhead, color = c.secondaryLabel)
        if (message != null) {
            androidx.compose.foundation.layout.Spacer(Modifier.height(14.dp))
            Text(message, style = IosType.footnote, color = c.secondaryLabel, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
        }
        androidx.compose.foundation.layout.Spacer(Modifier.height(28.dp))
        com.rustyfiles.android.ui.components.PillButton(
            "Open With…", icon = androidx.compose.material.icons.Icons.AutoMirrored.Rounded.OpenInNew,
            modifier = Modifier.size(width = 240.dp, height = 50.dp),
        ) { onOpen(file) }
    }
}
