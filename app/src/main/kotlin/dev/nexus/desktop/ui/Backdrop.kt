package dev.nexus.desktop.ui

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RadialGradient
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
enum class WallpaperStyle { AURORA, SUNSET, LAGOON, MERIDIAN, GRAPHITE, CUSTOM }

/** The wallpaper and a tiny copy of it that serves as its blurred version. */
@Immutable
class Backdrop(val image: ImageBitmap, val blurred: ImageBitmap, val size: IntSize)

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
                dstSize = backdrop.size,
                filterQuality = FilterQuality.High,
            )
        }
        drawRect(tint.copy(alpha = if (backdrop == null) 1f else opacity))
    }
}

fun renderBackdrop(style: WallpaperStyle, width: Int, height: Int, custom: Bitmap?): Backdrop {
    // The drawn wallpapers have soft shapes, so half the pixels of a large display look the same.
    val shrink = if (style == WallpaperStyle.CUSTOM) 1f else maxOf(1f, maxOf(width, height) / 1600f)
    val image = Bitmap.createBitmap((width / shrink).toInt(), (height / shrink).toInt(), Bitmap.Config.ARGB_8888)
    val canvas = Canvas(image)
    when {
        style == WallpaperStyle.CUSTOM && custom != null -> drawCropped(canvas, custom)
        style == WallpaperStyle.MERIDIAN -> meridian(canvas)
        style == WallpaperStyle.GRAPHITE -> canvas.drawColor(0xFF10151E.toInt())
        style == WallpaperStyle.SUNSET -> waves(canvas, SUNSET)
        style == WallpaperStyle.LAGOON -> waves(canvas, LAGOON)
        else -> waves(canvas, AURORA)
    }
    return Backdrop(image.asImageBitmap(), blur(image).asImageBitmap(), IntSize(width, height))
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

/** Sky from top to bottom, then two colours for every wave, from the back to the front. */
private val AURORA = longArrayOf(0xFF0B1040, 0xFF3A1D8C, 0xFF5B4BFF, 0xFF1E7BFF, 0xFFB03CFF, 0xFF5A2BE0, 0xFFFF4F9A, 0xFF7A2BD8, 0xFF2D5BFF, 0xFF120E48)
private val SUNSET = longArrayOf(0xFF2A0F3D, 0xFF8A2C5E, 0xFFFF7A4D, 0xFFE0457B, 0xFFFFB04A, 0xFFF0643C, 0xFFE8407A, 0xFF7A2470, 0xFF6A2A8C, 0xFF1C0B30)
private val LAGOON = longArrayOf(0xFF04202E, 0xFF07506A, 0xFF18B6C9, 0xFF0B6FA8, 0xFF3BE0B4, 0xFF0E93A6, 0xFF2A8CF0, 0xFF0B4F8C, 0xFF0F7C86, 0xFF03202C)

/** Broad overlapping waves of light. */
private fun waves(canvas: Canvas, colors: LongArray) {
    val w = canvas.width.toFloat()
    val h = canvas.height.toFloat()
    val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.DITHER_FLAG)
    paint.shader = vertical(h, colors[0], colors[1])
    canvas.drawRect(0f, 0f, w, h, paint)
    val step = maxOf(4f, w / 240f)
    val shade = Paint().apply { this.style = Paint.Style.STROKE; strokeJoin = Paint.Join.ROUND }
    for (i in 0 until (colors.size - 2) / 2) {
        val from = colors[2 + 2 * i].toInt()
        val to = colors[3 + 2 * i].toInt()
        // Each wave starts lower and is steeper than the one behind it.
        fun edge(x: Float): Float {
            val t = x / w
            return h * (0.30f + 0.17f * i - (0.30f - 0.05f * i) * (t - 0.5f) + 0.13f * sin(2 * PI * (0.62 * t + 0.21 * i)).toFloat())
        }
        val wave = Path().apply {
            moveTo(0f, edge(0f))
            var x = step
            while (x < w + step) {
                lineTo(x, edge(x))
                x += step
            }
            lineTo(w + step, h)
            lineTo(0f, h)
            close()
        }
        // The shade that a wave throws on the one behind makes them look folded. A row of ever
        // larger faint copies costs a hundredth of a real blur of this size.
        shade.color = 0x0A05060F
        for (s in 16 downTo 1) {
            shade.strokeWidth = h * 0.009f * s
            canvas.drawPath(wave, shade)
        }
        paint.shader = LinearGradient(0f, edge(w / 2) - h * 0.34f, w * 0.25f, h * 1.05f, intArrayOf(from, from, to), floatArrayOf(0f, 0.32f, 1f), Shader.TileMode.CLAMP)
        canvas.drawPath(wave, paint)
    }
    // Darker towards the edges, so that text and icons stand out.
    paint.shader = RadialGradient(w * 0.55f, h * 0.35f, maxOf(w, h) * 0.85f, 0x00000000, 0x99000008.toInt(), Shader.TileMode.CLAMP)
    canvas.drawRect(0f, 0f, w, h, paint)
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
