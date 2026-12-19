package com.rustyfiles.android.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import com.rustyfiles.android.data.ThemeMode

/** iOS system colors (Human Interface Guidelines), with rustyfiles' orange as the tint. */
@Immutable
data class IosColors(
    val dark: Boolean,
    val tint: Color,
    val background: Color,          // systemGroupedBackground
    val card: Color,                // secondarySystemGroupedBackground
    val elevated: Color,            // tertiary
    val label: Color,
    val secondaryLabel: Color,
    val tertiaryLabel: Color,
    val separator: Color,
    val fill: Color,                // tertiarySystemFill: search fields, segmented control track
    val bar: Color,                 // translucent navigation and tab bars
    val blue: Color,
    val green: Color,
    val red: Color,
    val yellow: Color,
    val purple: Color,
    val pink: Color,
    val teal: Color,
    val indigo: Color,
    val gray: Color,
    val folder: Color,
)

val LightIos = IosColors(
    dark = false,
    tint = Color(0xFFFF6A1A),
    background = Color(0xFFF2F2F7),
    card = Color(0xFFFFFFFF),
    elevated = Color(0xFFFFFFFF),
    label = Color(0xFF000000),
    secondaryLabel = Color(0x993C3C43),
    tertiaryLabel = Color(0x4D3C3C43),
    separator = Color(0x4A3C3C43),
    fill = Color(0x1F767680),
    bar = Color(0xE6F9F9F9),
    blue = Color(0xFF007AFF),
    green = Color(0xFF34C759),
    red = Color(0xFFFF3B30),
    yellow = Color(0xFFFFCC00),
    purple = Color(0xFFAF52DE),
    pink = Color(0xFFFF2D55),
    teal = Color(0xFF30B0C7),
    indigo = Color(0xFF5856D6),
    gray = Color(0xFF8E8E93),
    folder = Color(0xFF4DA8F5),
)

val DarkIos = IosColors(
    dark = true,
    tint = Color(0xFFFF7A33),
    background = Color(0xFF000000),
    card = Color(0xFF1C1C1E),
    elevated = Color(0xFF2C2C2E),
    label = Color(0xFFFFFFFF),
    secondaryLabel = Color(0x99EBEBF5),
    tertiaryLabel = Color(0x4DEBEBF5),
    separator = Color(0x99545458),
    fill = Color(0x3D767680),
    bar = Color(0xD91C1C1E),
    blue = Color(0xFF0A84FF),
    green = Color(0xFF30D158),
    red = Color(0xFFFF453A),
    yellow = Color(0xFFFFD60A),
    purple = Color(0xFFBF5AF2),
    pink = Color(0xFFFF375F),
    teal = Color(0xFF40C8E0),
    indigo = Color(0xFF5E5CE6),
    gray = Color(0xFF8E8E93),
    folder = Color(0xFF5AB4FF),
)

/** iOS text styles (Dynamic Type "Large" sizes). */
object IosType {
    val largeTitle = TextStyle(fontSize = 34.sp, lineHeight = 41.sp, fontWeight = FontWeight.Bold, letterSpacing = 0.37.sp)
    val title2 = TextStyle(fontSize = 22.sp, lineHeight = 28.sp, fontWeight = FontWeight.Bold, letterSpacing = 0.35.sp)
    val title3 = TextStyle(fontSize = 20.sp, lineHeight = 25.sp, fontWeight = FontWeight.SemiBold, letterSpacing = 0.38.sp)
    val headline = TextStyle(fontSize = 17.sp, lineHeight = 22.sp, fontWeight = FontWeight.SemiBold, letterSpacing = (-0.41).sp)
    val body = TextStyle(fontSize = 17.sp, lineHeight = 22.sp, letterSpacing = (-0.41).sp)
    val callout = TextStyle(fontSize = 16.sp, lineHeight = 21.sp, letterSpacing = (-0.32).sp)
    val subhead = TextStyle(fontSize = 15.sp, lineHeight = 20.sp, letterSpacing = (-0.24).sp)
    val footnote = TextStyle(fontSize = 13.sp, lineHeight = 18.sp, letterSpacing = (-0.08).sp)
    val caption = TextStyle(fontSize = 12.sp, lineHeight = 16.sp)
    val caption2 = TextStyle(fontSize = 11.sp, lineHeight = 13.sp, letterSpacing = 0.07.sp)
}

val LocalIos = staticCompositionLocalOf { LightIos }

object Ios {
    val colors: IosColors @Composable get() = LocalIos.current
}

@Composable
fun RustyTheme(mode: ThemeMode, content: @Composable () -> Unit) {
    val dark = when (mode) {
        ThemeMode.System -> isSystemInDarkTheme()
        ThemeMode.Light -> false
        ThemeMode.Dark -> true
    }
    val c = if (dark) DarkIos else LightIos
    val scheme = if (dark) {
        darkColorScheme(primary = c.tint, background = c.background, surface = c.card, onSurface = c.label, onBackground = c.label, surfaceVariant = c.elevated, outline = c.separator, error = c.red)
    } else {
        lightColorScheme(primary = c.tint, background = c.background, surface = c.card, onSurface = c.label, onBackground = c.label, surfaceVariant = c.elevated, outline = c.separator, error = c.red)
    }
    CompositionLocalProvider(LocalIos provides c) {
        MaterialTheme(colorScheme = scheme, content = content)
    }
}
