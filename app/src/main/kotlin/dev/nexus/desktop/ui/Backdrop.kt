package dev.nexus.desktop.ui

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Shader
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import kotlinx.serialization.Serializable
import kotlin.math.PI
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin

@Serializable
enum class WallpaperStyle { STRATA, MERIDIAN, GRAPHITE, CUSTOM }

/** The wallpaper and a tiny copy of it that serves as its blurred version. */
@Immutable
class Backdrop(val image: ImageBitmap, val blurred: ImageBitmap)

val LocalBackdrop = compositionLocalOf<Backdrop?> { null }

/**
 * Glass surface. It shows the blurred wallpaper behind itself rather than live content: that is
 * what keeps it cheap enough for a dozen surfaces on a phone, and text on it stays readable.
 */
fun Modifier.glass(shape: Shape, tint: Color = Palette.surface, opacity: Float = 0.80f) = composed {
    val backdrop = LocalBackdrop.current
    var origin by remember { mutableStateOf(Offset.Zero) }
    onGloballyPositioned { origin = it.positionInRoot() }.clip(shape).drawBehind {
        if (backdrop != null) {
            drawImage(
                backdrop.blurred,
                dstOffset = IntOffset(-origin.x.roundToInt(), -origin.y.roundToInt()),
                dstSize = IntSize(backdrop.image.width, backdrop.image.height),
                filterQuality = FilterQuality.High,
            )
        }
        drawRect(tint.copy(alpha = if (backdrop == null) 1f else opacity))
    }
}

fun renderBackdrop(style: WallpaperStyle, width: Int, height: Int, custom: Bitmap?): Backdrop {
    val image = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    val canvas = Canvas(image)
    when {
        style == WallpaperStyle.CUSTOM && custom != null -> drawCropped(canvas, custom)
        style == WallpaperStyle.MERIDIAN -> meridian(canvas)
        style == WallpaperStyle.GRAPHITE -> canvas.drawColor(0xFF10151E.toInt())
        else -> strata(canvas)
    }
    return Backdrop(image.asImageBitmap(), blur(image).asImageBitmap())
}

/** Halving step by step averages all pixels; bilinear upscaling while drawing then looks like a wide blur. */
private fun blur(source: Bitmap): Bitmap {
    var b = source
    while (min(b.width, b.height) > 24) b = Bitmap.createScaledBitmap(b, b.width / 2, b.height / 2, true)
    return b
}

private fun drawCropped(canvas: Canvas, b: Bitmap) {
    val scale = maxOf(canvas.width / b.width.toFloat(), canvas.height / b.height.toFloat())
    canvas.translate((canvas.width - b.width * scale) / 2, (canvas.height - b.height * scale) / 2)
    canvas.scale(scale, scale)
    canvas.drawBitmap(b, 0f, 0f, Paint(Paint.FILTER_BITMAP_FLAG))
}

private fun vertical(h: Float, top: Long, bottom: Long) =
    LinearGradient(0f, 0f, 0f, h, top.toInt(), bottom.toInt(), Shader.TileMode.CLAMP)

/** Layered ridges, darkest in front. */
private fun strata(canvas: Canvas) {
    val w = canvas.width.toFloat()
    val h = canvas.height.toFloat()
    val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.DITHER_FLAG)
    paint.shader = vertical(h, 0xFF101826, 0xFF23314A)
    canvas.drawRect(0f, 0f, w, h, paint)
    val layers = longArrayOf(0xFF223048, 0xFF1C283D, 0xFF172133, 0xFF121A29, 0xFF0D131E)
    val edge = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        this.style = Paint.Style.STROKE
        strokeWidth = maxOf(1f, h / 1100f)
        color = 0x24C8D6EE
    }
    layers.forEachIndexed { i, color ->
        val base = h * (0.38f + 0.13f * i)
        val ridge = Path()
        var x = 0f
        while (x <= w + 8f) {
            val t = x / w
            val y = base +
                h * 0.075f * sin(2 * PI * (t * (0.8 + 0.22 * i) + 0.31 * i)).toFloat() +
                h * 0.022f * sin(2 * PI * (t * (2.3 + 0.5 * i) + 0.17 * i)).toFloat()
            if (x == 0f) ridge.moveTo(x, y) else ridge.lineTo(x, y)
            x += 8f
        }
        val fill = Path(ridge).apply { lineTo(w + 8f, h); lineTo(0f, h); close() }
        paint.shader = null
        paint.color = color.toInt()
        canvas.drawPath(fill, paint)
        canvas.drawPath(ridge, edge)
    }
}

/** Fine arcs around a point outside the screen. */
private fun meridian(canvas: Canvas) {
    val w = canvas.width.toFloat()
    val h = canvas.height.toFloat()
    canvas.drawPaint(Paint(Paint.DITHER_FLAG).apply { shader = vertical(h, 0xFF141B28, 0xFF0C111A) })
    val line = Paint(Paint.ANTI_ALIAS_FLAG).apply { this.style = Paint.Style.STROKE; strokeWidth = maxOf(1f, h / 1200f) }
    val reach = w + h
    for (i in 1..34) {
        line.color = Color(0xFFC8D6EE).copy(alpha = if (i % 6 == 0) 0.20f else 0.07f).let { android.graphics.Color.argb(it.alpha, it.red, it.green, it.blue) }
        canvas.drawCircle(w * 0.86f, h * 1.12f, reach * i / 34f, line)
    }
}
