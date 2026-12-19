package com.rustyfiles.android.ui.components

import android.os.Build
import android.view.WindowManager
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogWindowProvider
import com.kyant.backdrop.Backdrop
import com.kyant.backdrop.drawBackdrop
import com.kyant.backdrop.effects.blur
import com.kyant.backdrop.effects.lens
import com.kyant.backdrop.effects.vibrancy
import com.kyant.backdrop.highlight.Highlight
import com.kyant.backdrop.shadow.Shadow
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosColors

/**
 * Liquid Glass, the material of iOS 26 and 27, in two strengths:
 *
 * - [liquidGlass]: real glass for what floats above the app (the tab bar, the operations pill, banners, the Ferry offer): it
 *   blurs and bends what is behind it at its edges (a lens), brightens it, and catches light on its rim. Needs a [Backdrop] of the
 *   content under it ([LocalBackdrop], set by the app's shell). Blur needs Android 12, the lens Android 13; below that it is a
 *   frosted fill.
 * - [glass]: for controls that sit on the page itself (bar buttons, search fields, toolbars, thumbs): a translucent fill with the
 *   same specular rim and sheen, drawn behind the content. It draws nothing while it has no size, so an empty group shows no pill.
 */
val LocalBackdrop = staticCompositionLocalOf<Backdrop?> { null }

/** Inside a glass group (the buttons of a navigation bar share one capsule): controls draw no glass of their own. */
val LocalGlassGroup = compositionLocalOf { false }

/** Off in tests whose renderer has no shaders. */
object GlassConfig {
    @Volatile var realGlass: Boolean = true
}

private fun canBlur() = Build.VERSION.SDK_INT >= 31

/** The fill a glass surface gets: lighter in light mode, smoky in dark; more opaque where nothing behind is blurred. */
fun IosColors.glassFill(blurred: Boolean): Color = when {
    dark && blurred -> Color(0xFF2C2C2E).copy(alpha = 0.38f)
    dark -> Color(0xFF2C2C2E).copy(alpha = 0.86f)
    blurred -> Color(0xFFFFFFFF).copy(alpha = 0.46f)
    else -> Color(0xFFFFFFFF).copy(alpha = 0.82f)
}

@Composable
fun Modifier.liquidGlass(shape: Shape, tint: Color = Color.Unspecified, elevated: Boolean = true): Modifier {
    val c = Ios.colors
    val backdrop = LocalBackdrop.current
    if (backdrop == null || !GlassConfig.realGlass) return glass(shape, tint = tint, elevated = elevated)
    val blurred = canBlur()
    val fill = if (tint != Color.Unspecified) tint else c.glassFill(blurred)
    val dark = c.dark
    return this.drawBackdrop(
        backdrop = backdrop,
        shape = { shape },
        effects = {
            vibrancy()
            blur(if (dark) 10.dp.toPx() else 6.dp.toPx())
            lens(14.dp.toPx(), 28.dp.toPx(), chromaticAberration = false)
        },
        highlight = { Highlight.Default.copy(alpha = if (dark) 0.55f else 0.9f) },
        shadow = if (elevated) ({ Shadow(radius = 22.dp, color = Color.Black.copy(alpha = if (dark) 0.35f else 0.12f)) }) else null,
        onDrawSurface = { drawRect(fill) },
    )
}

@Composable
fun Modifier.glass(shape: Shape, tint: Color = Color.Unspecified, elevated: Boolean = false): Modifier {
    val c = Ios.colors
    val fill = if (tint != Color.Unspecified) tint else c.glassFill(false)
    val dark = c.dark
    val base = if (elevated) this.shadow(14.dp, shape, ambientColor = Color.Black.copy(alpha = 0.18f), spotColor = Color.Black.copy(alpha = 0.18f)) else this
    return base.drawBehind { drawGlass(shape, fill, dark) }
}

/** Fill, a sheen over the top half, and a rim that is brightest at the top-left, where the light comes from. */
fun DrawScope.drawGlass(shape: Shape, fill: Color, dark: Boolean) {
    if (size.width < 1f || size.height < 1f) return
    val outline = shape.createOutline(size, layoutDirection, this)
    drawOutline(outline, fill)
    val path = Path().apply {
        when (outline) {
            is Outline.Rectangle -> addRect(outline.rect)
            is Outline.Rounded -> addRoundRect(outline.roundRect)
            is Outline.Generic -> addPath(outline.path)
        }
    }
    clipPath(path) {
        drawRect(
            Brush.verticalGradient(
                0f to Color.White.copy(alpha = if (dark) 0.10f else 0.38f),
                0.5f to Color.White.copy(alpha = 0f),
                endY = size.height,
            ),
        )
    }
    val stroke = 1.dp.toPx()
    drawOutline(
        outline,
        Brush.linearGradient(
            0f to Color.White.copy(alpha = if (dark) 0.42f else 0.95f),
            0.45f to Color.White.copy(alpha = if (dark) 0.06f else 0.25f),
            1f to Color.White.copy(alpha = if (dark) 0.22f else 0.70f),
            start = Offset.Zero, end = Offset(size.width, size.height),
        ),
        style = Stroke(stroke),
    )
    if (!dark) drawOutline(outline, Color.Black.copy(alpha = 0.06f), style = Stroke(stroke / 2))
}

/**
 * Glass for dialogs (sheets, alerts, action sheets): they live in windows of their own, so they ask the system to blur the app
 * behind the whole window (Android 12+, where the device allows cross-window blur) and dim it less. Returns whether it blurs, so the
 * surface can be translucent.
 */
@Composable
fun dialogGlass(dim: Float = 0.18f): Boolean {
    val window = (LocalView.current.parent as? DialogWindowProvider)?.window ?: return false
    val blurs = canBlur() && GlassConfig.realGlass && window.windowManager.isCrossWindowBlurEnabled
    SideEffect {
        window.setDimAmount(if (blurs) dim else 0.35f)
        if (blurs) {
            window.addFlags(WindowManager.LayoutParams.FLAG_BLUR_BEHIND)
            window.attributes = window.attributes.apply { blurBehindRadius = 48 }
        }
    }
    return blurs
}

/** The surface color of a dialog card: see-through over the blurred app, else solid. */
fun IosColors.dialogFill(blurs: Boolean): Color = when {
    dark && blurs -> Color(0xFF1C1C1E).copy(alpha = 0.72f)
    dark -> Color(0xFF2C2C2E)
    blurs -> Color(0xFFF7F7FA).copy(alpha = 0.78f)
    else -> Color(0xFFF7F7FA)
}
