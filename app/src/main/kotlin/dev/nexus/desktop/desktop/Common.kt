package dev.nexus.desktop.desktop

import android.content.ClipData
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Point
import android.view.View
import androidx.annotation.StringRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.nexus.desktop.data.DesktopItem
import dev.nexus.desktop.ui.ControlShape
import dev.nexus.desktop.ui.Glyph
import dev.nexus.desktop.ui.IconShape
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.accentColor
import dev.nexus.engine.FileEntry
import dev.nexus.engine.FileKind

@Composable
fun text(@StringRes id: Int, vararg args: Any) = stringResource(id, *args)

fun kindIcon(kind: FileKind) = when (kind) {
    FileKind.FOLDER -> Icons.FolderFill
    FileKind.IMAGE -> Icons.Image
    FileKind.VIDEO -> Icons.FilmStrip
    FileKind.AUDIO -> Icons.MusicNote
    FileKind.DOCUMENT -> Icons.FileText
    FileKind.ARCHIVE -> Icons.FileZip
    FileKind.APP -> Icons.AndroidLogo
    FileKind.CODE -> Icons.FileCode
    FileKind.OTHER -> Icons.File
}

/** Name of anything that can be pinned: an internal app, an installed app or a file. */
@Composable
fun targetLabel(target: String): String {
    val container = LocalContainer.current
    val apps by container.apps.apps.collectAsStateWithLifecycle()
    return when {
        target.startsWith(DesktopItem.FILE) -> container.files.nameOf(target.removePrefix(DesktopItem.FILE))
        else -> InternalApp.ofKey(target)?.let { text(it.label) } ?: remember(apps, target) { apps.find { it.key == target } }?.label.orEmpty()
    }
}

@Composable
fun TargetIcon(target: String, size: Dp, fileKind: FileKind = FileKind.OTHER) {
    val container = LocalContainer.current
    val internal = InternalApp.ofKey(target)
    when {
        internal != null -> InternalIcon(internal, size)
        target.startsWith(DesktopItem.FILE) -> Glyph(kindIcon(fileKind), size = size * 0.82f, tint = if (fileKind == FileKind.FOLDER) accentColor else Palette.text)
        else -> {
            val apps by container.apps.apps.collectAsStateWithLifecycle()
            val app = remember(apps, target) { apps.find { it.key == target } }
            val icon by produceState<ImageBitmap?>(null, app) { value = app?.let { container.apps.icon(it) } }
            Box(Modifier.size(size), contentAlignment = Alignment.Center) {
                icon?.let { Image(it, null, Modifier.size(size).clip(IconShape)) } ?: if (app == null) Glyph(Icons.AndroidLogo, size = size * 0.8f, tint = Palette.muted) else Unit
            }
        }
    }
}

@Composable
private fun InternalIcon(app: InternalApp, size: Dp) = Box(
    Modifier.size(size).background(Brush.verticalGradient(app.colors), IconShape),
    contentAlignment = Alignment.Center,
) { Glyph(app.icon, size = size * 0.58f, tint = Color.White) }

/** Converts pointer positions of one element to root coordinates, where menus are placed. */
class RootAnchor {
    var coordinates: LayoutCoordinates? = null

    fun toRoot(p: Offset): Offset = coordinates?.takeIf { it.isAttached }?.localToRoot(p) ?: p

    /** Where a menu that belongs to a button starts. */
    val below get() = toRoot(Offset(0f, coordinates?.size?.height?.toFloat() ?: 0f))
}

@Composable
fun rememberAnchor() = remember { RootAnchor() }

fun Modifier.anchor(a: RootAnchor) = onGloballyPositioned { a.coordinates = it }

/** Files being dragged inside NEXUS. */
class FileDrag(val entries: List<FileEntry>)

/** Starts a system drag, so files can also be dropped on other apps that accept them. */
fun startFileDrag(view: View, desktop: Desktop, entries: List<FileEntry>, accent: Int) {
    if (entries.isEmpty()) return
    val uris = entries.filter { !it.isDir }.mapNotNull { desktop.shareUri(it.path) }
    val label = if (entries.size == 1) entries[0].name else "${entries[0].name}  +${entries.size - 1}"
    val data = ClipData.newPlainText("nexus", label).takeIf { uris.isEmpty() }
        ?: ClipData.newUri(view.context.contentResolver, label, uris[0]).apply { uris.drop(1).forEach { addItem(ClipData.Item(it)) } }
    val flags = if (uris.isEmpty()) 0 else View.DRAG_FLAG_GLOBAL or View.DRAG_FLAG_GLOBAL_URI_READ
    view.startDragAndDrop(data, LabelShadow(view, label, accent), FileDrag(entries), flags)
}

private class LabelShadow(view: View, private val label: String, private val accent: Int) : View.DragShadowBuilder(view) {
    private val scale = view.resources.displayMetrics.density
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { textSize = 13 * scale }
    private val shown = if (label.length > 40) label.take(39) + "…" else label

    override fun onProvideShadowMetrics(size: Point, touch: Point) {
        size.set((paint.measureText(shown) + 28 * scale).toInt(), (34 * scale).toInt())
        touch.set((-8 * scale).toInt().coerceAtLeast(0), size.y / 2)
    }

    override fun onDrawShadow(canvas: Canvas) {
        val h = 34 * scale
        val w = paint.measureText(shown) + 28 * scale
        paint.color = Palette.raised.toArgb()
        canvas.drawRoundRect(0f, 0f, w, h, 6 * scale, 6 * scale, paint)
        paint.color = accent
        canvas.drawRect(0f, 0f, 3 * scale, h, paint)
        paint.color = Palette.text.toArgb()
        canvas.drawText(shown, 14 * scale, h / 2 + 5 * scale, paint)
    }
}

/** Accepts files dragged from NEXUS and outlines itself while they hover. */
fun Modifier.fileDrop(enabled: Boolean = true, onDrop: (List<FileEntry>) -> Unit): Modifier = if (!enabled) this else composed {
    val drop by rememberUpdatedState(onDrop)
    var over by remember { mutableStateOf(false) }
    val target = remember {
        object : DragAndDropTarget {
            override fun onEntered(event: DragAndDropEvent) {
                over = true
            }

            override fun onExited(event: DragAndDropEvent) {
                over = false
            }

            override fun onEnded(event: DragAndDropEvent) {
                over = false
            }

            override fun onDrop(event: DragAndDropEvent): Boolean {
                over = false
                val drag = event.toAndroidDragEvent().localState as? FileDrag ?: return false
                drop(drag.entries)
                return true
            }
        }
    }
    val accent = accentColor
    then(if (over) Modifier.background(accent.copy(alpha = 0.10f), ControlShape).border(1.5.dp, accent, ControlShape) else Modifier)
        .dragAndDropTarget({ it.toAndroidDragEvent().localState is FileDrag }, target)
}
