package com.rustyfiles.android.ui.components

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType
import kotlinx.coroutines.launch

data class MenuAction(
    val label: String,
    val icon: ImageVector,
    val destructive: Boolean = false,
    val checked: Boolean = false,
    val onClick: () -> Unit,
)

/** A context menu: a row of big actions on top (Copy, Move, Share), then groups of rows split by dividers. */
class ContextMenuSpec(val anchor: Rect, val top: List<MenuAction>, val groups: List<List<MenuAction>>)

/**
 * The context menu of iOS 26 Files: a long press lifts a liquid glass menu right where the finger is, over the item,
 * growing out of it. One menu at a time, drawn above everything by [ContextMenuHost].
 */
object ContextMenu {
    var spec by mutableStateOf<ContextMenuSpec?>(null)
        private set

    /** Where the last long press happened (the pressed row or tile, in root coordinates), set by the rows themselves. */
    var lastAnchor: Rect = Rect.Zero

    fun show(top: List<MenuAction>, groups: List<List<MenuAction>>, anchor: Rect = lastAnchor) {
        spec = ContextMenuSpec(anchor, top, groups.filter { it.isNotEmpty() })
    }

    fun dismiss() {
        spec = null
    }
}

@Composable
fun ContextMenuHost() {
    val spec = ContextMenu.spec
    // keep the last menu on screen while it shrinks away
    var shown by remember { mutableStateOf<ContextMenuSpec?>(null) }
    val progress = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(spec) {
        if (spec != null) {
            shown = spec
            progress.snapTo(0f)
            progress.animateTo(1f, spring(dampingRatio = 0.74f, stiffness = 520f))
        } else if (shown != null) {
            progress.animateTo(0f, tween(150))
            shown = null
        }
    }
    val s = shown ?: return
    // the finger that long-pressed is still down when the menu appears under it: lifting it must not pick an item
    var armed by remember(s) { mutableStateOf(false) }
    LaunchedEffect(s) {
        kotlinx.coroutines.delay(350)
        armed = true
    }
    BackHandler(spec != null) { ContextMenu.dismiss() }
    val c = Ios.colors
    val density = LocalDensity.current
    val insets = WindowInsets.safeDrawing
    val top = insets.getTop(density)
    val bottom = insets.getBottom(density)
    val margin = with(density) { 12.dp.roundToPx() }
    Layout(
        modifier = Modifier.pointerInput(s) {
            awaitPointerEventScope {
                while (true) {
                    val e = awaitPointerEvent(PointerEventPass.Initial)
                    if (!armed) {
                        e.changes.forEach { it.consume() }
                        if (e.changes.none { it.pressed }) armed = true
                    }
                }
            }
        },
        content = {
            Box(
                Modifier.fillMaxSize()
                    .background(Color.Black.copy(alpha = (if (c.dark) 0.28f else 0.10f) * progress.value))
                    .pointerInput(Unit) { detectTapGestures { ContextMenu.dismiss() } },
            )
            Menu(s) { action ->
                ContextMenu.dismiss()
                scope.launch { action.onClick() }
            }
        },
    ) { measurables, constraints ->
        val scrim = measurables[0].measure(constraints)
        val menu = measurables[1].measure(constraints.copy(minWidth = 0, minHeight = 0, maxHeight = (constraints.maxHeight - top - bottom - 2 * margin).coerceAtLeast(0)))
        layout(constraints.maxWidth, constraints.maxHeight) {
            scrim.place(0, 0)
            val a = s.anchor
            val x = (a.left.toInt() + margin * 2).coerceIn(margin, (constraints.maxWidth - menu.width - margin).coerceAtLeast(margin))
            val wanted = a.top.toInt() - margin / 2
            val y = wanted.coerceIn(top + margin, (constraints.maxHeight - bottom - margin - menu.height).coerceAtLeast(top + margin))
            // grow from the pressed point
            val ox = ((a.left + margin * 3 - x) / menu.width.coerceAtLeast(1)).coerceIn(0f, 1f)
            val oy = ((a.center.y - y) / menu.height.coerceAtLeast(1)).coerceIn(0f, 1f)
            val origin = TransformOrigin(ox, oy)
            menu.placeWithLayer(x, y) {
                val p = progress.value
                val sc = 0.55f + 0.45f * p
                scaleX = sc
                scaleY = sc
                alpha = p.coerceIn(0f, 1f)
                transformOrigin = origin
            }
        }
    }
}

@Composable
private fun Menu(spec: ContextMenuSpec, onPick: (MenuAction) -> Unit) {
    val c = Ios.colors
    val shape = RoundedCornerShape(34.dp)
    Column(
        Modifier.width(262.dp).liquidGlass(shape, tint = c.dialogFill(true)).clip(shape).padding(vertical = 6.dp),
    ) {
        if (spec.top.isNotEmpty()) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp)) {
                spec.top.forEach { a ->
                    Column(
                        Modifier.weight(1f).clip(RoundedCornerShape(20.dp)).iosPress({ onPick(a) }).padding(top = 12.dp, bottom = 10.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Icon(a.icon, null, tint = if (a.destructive) c.red else c.label, modifier = Modifier.size(24.dp))
                        Spacer(Modifier.height(6.dp))
                        Text(a.label, style = IosType.footnote.copy(fontSize = 14.sp, fontWeight = FontWeight.Medium), color = if (a.destructive) c.red else c.label, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
                    }
                }
            }
            if (spec.groups.isNotEmpty()) Divider()
        }
        spec.groups.forEachIndexed { gi, group ->
            val checks = group.any { it.checked }
            group.forEach { a -> Item(a, checks) { onPick(a) } }
            if (gi < spec.groups.lastIndex) Divider()
        }
    }
}

@Composable
private fun Divider() {
    val c = Ios.colors
    Box(Modifier.padding(horizontal = 26.dp, vertical = 6.dp).fillMaxWidth().height(1.dp).background(c.separator.copy(alpha = if (c.dark) 0.5f else 0.35f)))
}

@Composable
private fun Item(a: MenuAction, checks: Boolean, onClick: () -> Unit) {
    val c = Ios.colors
    val tint = if (a.destructive) c.red else c.label
    Row(
        Modifier.padding(horizontal = 8.dp).fillMaxWidth().heightIn(min = 46.dp).clip(RoundedCornerShape(16.dp)).iosPress(onClick)
            .padding(start = if (checks) 6.dp else 16.dp, end = 14.dp, top = 9.dp, bottom = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Start,
    ) {
        if (checks) {
            Box(Modifier.width(20.dp), contentAlignment = Alignment.Center) {
                if (a.checked) Icon(Icons.Rounded.Check, null, tint = c.label, modifier = Modifier.size(16.dp))
            }
            Spacer(Modifier.width(4.dp))
        }
        Icon(a.icon, null, tint = tint, modifier = Modifier.size(23.dp))
        Spacer(Modifier.width(16.dp))
        Text(a.label, style = IosType.body, color = tint, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}
