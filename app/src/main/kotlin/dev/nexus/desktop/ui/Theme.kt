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
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.nexus.desktop.R
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable

/** Highlight colours the user can pick. All reach 4.5:1 on [Palette.surface]. */
@Serializable
enum class Accent(val color: Color) {
    BRASS(Color(0xFFD9B27C)),
    GLACIER(Color(0xFF9CC3E4)),
    SAGE(Color(0xFF9FCBAA)),
    CORAL(Color(0xFFE3A493)),
}

object Palette {
    val ink = Color(0xFF0A0E16)
    val surface = Color(0xFF131923)
    val raised = Color(0xFF1B2330)
    val line = Color(0x1FC8D6EE)
    val text = Color(0xFFE6EAF1)
    val muted = Color(0xFF99A5B8)
    val danger = Color(0xFFE88B84)
    val good = Color(0xFF9FCBAA)
}

val Plex = FontFamily(
    Font(R.font.plex_sans_regular, FontWeight.Normal),
    Font(R.font.plex_sans_medium, FontWeight.Medium),
    Font(R.font.plex_sans_semibold, FontWeight.SemiBold),
)
val PlexMono = FontFamily(Font(R.font.plex_mono_regular))

object Type {
    val display = TextStyle(fontFamily = Plex, fontSize = 40.sp, lineHeight = 44.sp, letterSpacing = (-0.8).sp)
    val title = TextStyle(fontFamily = Plex, fontSize = 18.sp, lineHeight = 24.sp, fontWeight = FontWeight.SemiBold)
    val body = TextStyle(fontFamily = Plex, fontSize = 14.sp, lineHeight = 20.sp)
    val strong = body.copy(fontWeight = FontWeight.Medium)
    val small = TextStyle(fontFamily = Plex, fontSize = 12.sp, lineHeight = 16.sp)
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
                drawRoundRect(accent, cornerRadius = CornerRadius(6.dp.toPx()), style = Stroke(1.5.dp.toPx()))
            }
        }
    }
}
