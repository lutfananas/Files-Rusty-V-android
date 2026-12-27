package dev.nexus.desktop.ui

import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.HoverInteraction
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.invalidateDraw
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.nexus.desktop.R
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable

/** Highlight colours the user can pick. All reach 4.5:1 on [Palette.surface]. */
@Serializable
enum class Accent(val color: Color) {
    AZURE(Color(0xFF6BB2FF)),
    MINT(Color(0xFF5FD9A4)),
    CORAL(Color(0xFFFF9580)),
    BRASS(Color(0xFFF2BE6B)),
    ORCHID(Color(0xFFCB9DFF)),
}

object Palette {
    val ink = Color(0xFF08090D)
    val surface = Color(0xFF15171C)
    val raised = Color(0xFF282B33)
    val line = Color(0x1FFFFFFF)
    val text = Color(0xFFF5F6F9)
    val muted = Color(0xFFA9AFBC)
    val danger = Color(0xFFFF8279)
    val good = Color(0xFF5FD9A4)
}

@OptIn(ExperimentalTextApi::class)
private fun inter(weight: FontWeight) = Font(R.font.inter, weight, variationSettings = FontVariation.Settings(weight, FontStyle.Normal))

val Inter = FontFamily(inter(FontWeight.Light), inter(FontWeight.Normal), inter(FontWeight.Medium), inter(FontWeight.SemiBold))
val PlexMono = FontFamily(Font(R.font.plex_mono_regular))

object Type {
    val display = TextStyle(fontFamily = Inter, fontSize = 60.sp, lineHeight = 64.sp, letterSpacing = (-2).sp, fontWeight = FontWeight.Light)
    val title = TextStyle(fontFamily = Inter, fontSize = 18.sp, lineHeight = 24.sp, fontWeight = FontWeight.SemiBold)
    val body = TextStyle(fontFamily = Inter, fontSize = 14.sp, lineHeight = 20.sp)
    val strong = body.copy(fontWeight = FontWeight.Medium)
    val small = TextStyle(fontFamily = Inter, fontSize = 12.sp, lineHeight = 16.sp)
    val mono = TextStyle(fontFamily = PlexMono, fontSize = 13.sp, lineHeight = 19.sp)
}

@Composable
fun NexusTheme(accent: Accent, content: @Composable () -> Unit) {
    val scheme = darkColorScheme(
        primary = accent.color,
        onPrimary = Palette.ink,
        background = Palette.ink,
        onBackground = Palette.text,
        surface = Palette.surface,
        onSurface = Palette.text,
        surfaceVariant = Palette.raised,
        onSurfaceVariant = Palette.muted,
        outline = Palette.line,
        error = Palette.danger,
    )
    MaterialTheme(scheme) {
        CompositionLocalProvider(
            LocalIndication provides FlatIndication(accent.color),
            LocalContentColor provides Palette.text,
            LocalTextStyle provides Type.body,
            content = content,
        )
    }
}

val accentColor @Composable get() = MaterialTheme.colorScheme.primary

/** Hover and press tint plus a visible keyboard focus ring; ripples look wrong under a mouse pointer. */
private data class FlatIndication(val accent: Color) : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode = Node(interactionSource, accent)

    private class Node(val source: InteractionSource, val accent: Color) : Modifier.Node(), DrawModifierNode {
        private var hovered = 0
        private var pressed = 0
        private var focused = 0

        override fun onAttach() {
            coroutineScope.launch {
                source.interactions.collect {
                    when (it) {
                        is HoverInteraction.Enter -> hovered++
                        is HoverInteraction.Exit -> hovered--
                        is PressInteraction.Press -> pressed++
                        is PressInteraction.Release, is PressInteraction.Cancel -> pressed--
                        is FocusInteraction.Focus -> focused++
                        is FocusInteraction.Unfocus -> focused--
                    }
                    invalidateDraw()
                }
            }
        }

        override fun ContentDrawScope.draw() {
            val alpha = if (pressed > 0) 0.14f else if (hovered > 0) 0.08f else 0f
            if (alpha > 0f) drawRect(Palette.text.copy(alpha = alpha))
            drawContent()
            if (focused > 0) {
                drawRoundRect(accent, cornerRadius = CornerRadius(10.dp.toPx()), style = Stroke(1.5.dp.toPx()))
            }
        }
    }
}
