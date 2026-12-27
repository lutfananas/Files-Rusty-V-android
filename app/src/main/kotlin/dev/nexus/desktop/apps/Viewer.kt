package dev.nexus.desktop.apps

import android.view.KeyEvent
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import dev.nexus.desktop.R
import dev.nexus.desktop.data.PdfPages
import dev.nexus.desktop.desktop.LocalContainer
import dev.nexus.desktop.desktop.text
import dev.nexus.desktop.ui.EmptyState
import dev.nexus.desktop.ui.IconAction
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.PanelShape
import dev.nexus.desktop.ui.glass
import dev.nexus.engine.FileEntry
import dev.nexus.engine.FileKind
import dev.nexus.engine.ListOptions
import kotlinx.coroutines.CancellationException

/** Pictures and PDF files. */
@Composable
fun Viewer(windowId: Int, start: String?) {
    val path = start ?: return
    val name = LocalContainer.current.files.nameOf(path)
    if (name.endsWith(".pdf", ignoreCase = true)) Pdf(path) else Picture(windowId, path)
}

@Composable
private fun Picture(windowId: Int, path: String) {
    val container = LocalContainer.current
    val desktop = container.desktop
    // Pictures of the same folder, for the arrow keys.
    val siblings by produceState(emptyList<FileEntry>(), container.files.parentOf(path)) {
        val folder = container.files.parentOf(path) ?: return@produceState
        value = runCatching { container.files.list(folder, ListOptions()) }.getOrDefault(emptyList()).filter { it.kind == FileKind.IMAGE }
    }
    val at = siblings.indexOfFirst { it.path == path }
    fun show(step: Int): Boolean {
        val next = siblings.getOrNull(at + step) ?: return false
        if (at >= 0) desktop.setContent(windowId, next.name, next.path)
        return at >= 0
    }
    val move by rememberUpdatedState(::show)
    var scale by remember(path) { mutableFloatStateOf(1f) }
    var shift by remember(path) { mutableStateOf(Offset.Zero) }
    fun zoom(factor: Float) {
        scale = (scale * factor).coerceIn(1f, 12f)
        if (scale == 1f) shift = Offset.Zero
    }
    DisposableEffect(windowId) {
        desktop.setKeyHandler(windowId) { e ->
            when (e.keyCode) {
                KeyEvent.KEYCODE_DPAD_LEFT -> move(-1)
                KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.KEYCODE_SPACE -> move(1)
                else -> false
            }
        }
        onDispose { desktop.setKeyHandler(windowId, null) }
    }
    var failed by remember(path) { mutableStateOf(false) }
    val image by produceState<ImageBitmap?>(null, path, at) {
        val entry = siblings.getOrNull(at) ?: FileEntry(container.files.nameOf(path), path, FileKind.IMAGE)
        container.thumbnails.load(entry, MAX_PX)?.let { value = it } ?: run { failed = true }
    }
    Box(Modifier.fillMaxSize().background(Palette.ink).clipToBounds()) {
        val b = image
        if (failed) EmptyState(Icons.Warning, text(R.string.cannot_show))
        if (b != null && !failed) {
            Image(
                b,
                container.files.nameOf(path),
                Modifier
                    .fillMaxSize()
                    .pointerInput(path) {
                        awaitPointerEventScope {
                            while (true) {
                                val e = awaitPointerEvent()
                                if (e.type == PointerEventType.Scroll) zoom(if (e.changes.first().scrollDelta.y < 0) 1.15f else 1 / 1.15f)
                            }
                        }
                    }
                    .pointerInput(path) {
                        detectTransformGestures { _, pan, z, _ ->
                            zoom(z)
                            if (scale > 1f) {
                                val x = size.width * (scale - 1) / 2
                                val y = size.height * (scale - 1) / 2
                                shift = Offset((shift.x + pan.x).coerceIn(-x, x), (shift.y + pan.y).coerceIn(-y, y))
                            }
                        }
                    }
                    .pointerInput(path) { detectTapGestures(onDoubleTap = { zoom(if (scale > 1f) 0f else 2.5f) }) }
                    .graphicsLayer {
                        scaleX = scale
                        scaleY = scale
                        translationX = shift.x
                        translationY = shift.y
                    },
                contentScale = ContentScale.Fit,
            )
        }
        Row(Modifier.align(Alignment.BottomCenter).padding(12.dp).glass(PanelShape, opacity = 0.85f).padding(4.dp), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            IconAction(Icons.CaretLeft, text(R.string.previous), enabled = at > 0) { show(-1) }
            IconAction(Icons.Minus, text(R.string.zoom_out), enabled = scale > 1f) { zoom(1 / 1.5f) }
            IconAction(Icons.Plus, text(R.string.zoom_in)) { zoom(1.5f) }
            IconAction(Icons.CaretRight, text(R.string.next), enabled = at >= 0 && at < siblings.lastIndex) { show(1) }
        }
    }
}

private const val MAX_PX = 4096

@Composable
private fun Pdf(path: String) {
    val context = LocalContext.current
    var failed by remember(path) { mutableStateOf(false) }
    val pages by produceState<PdfPages?>(null, path) {
        val opened = try {
            PdfPages(context, path)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // Damaged, locked with a password, or no longer there.
            failed = true
            return@produceState
        }
        value = opened
        awaitDispose { opened.close() }
    }
    if (failed) return EmptyState(Icons.Warning, text(R.string.cannot_show))
    val p = pages ?: return
    BoxWithConstraints(Modifier.fillMaxSize().background(Palette.ink)) {
        val px = constraints.maxWidth.coerceIn(200, 2000)
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(10.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            items(p.count) { i ->
                val page by produceState<ImageBitmap?>(null, i, px) { value = runCatching { p.render(i, px) }.getOrNull()?.asImageBitmap() }
                val b = page
                if (b != null) Image(b, "${i + 1}", Modifier.widthIn(max = 1000.dp).fillMaxWidth(), contentScale = ContentScale.FillWidth)
                else Box(Modifier.widthIn(max = 1000.dp).fillMaxWidth().aspectRatio(0.707f).background(Color.White.copy(alpha = 0.08f)))
            }
        }
    }
}
