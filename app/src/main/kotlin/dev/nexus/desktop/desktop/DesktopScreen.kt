package dev.nexus.desktop.desktop

import android.graphics.BitmapFactory
import android.graphics.Rect
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.layout.positionOnScreen
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.nexus.desktop.Container
import dev.nexus.desktop.data.Settings
import dev.nexus.desktop.ui.Backdrop
import dev.nexus.desktop.ui.LocalBackdrop
import dev.nexus.desktop.ui.LocalTextInputTracker
import dev.nexus.desktop.ui.MenuCard
import dev.nexus.desktop.ui.NexusTheme
import dev.nexus.desktop.ui.NxButton
import dev.nexus.desktop.ui.NxTextField
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.PanelShape
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.WallpaperStyle
import dev.nexus.desktop.ui.glass
import dev.nexus.desktop.ui.renderBackdrop
import dev.nexus.windowing.Size
import dev.nexus.windowing.WindowManager
import dev.nexus.windowing.WindowMode
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.math.roundToInt

val LocalContainer = staticCompositionLocalOf<Container> { error("No container") }

/** File in the private folder that holds the user's own wallpaper. */
const val CUSTOM_WALLPAPER = "wallpaper"

@Composable
fun DesktopRoot(container: Container) {
    val settings by container.settings.state.collectAsStateWithLifecycle()
    val s = settings ?: return Box(Modifier.fillMaxSize().background(Palette.ink))
    val density = LocalDensity.current
    val config = LocalResources.current.configuration
    // A desktop needs more room than a phone interface at the same physical size.
    val scale = if (s.uiScale > 0) s.uiScale else if (config.smallestScreenWidthDp < 600) 0.85f else 1f
    CompositionLocalProvider(
        LocalContainer provides container,
        LocalDensity provides Density(density.density * scale, density.fontScale),
        LocalTextInputTracker provides container.desktop::trackTextInput,
    ) {
        NexusTheme(s.accent) { DesktopScreen(container.desktop, s) }
    }
}

@Composable
private fun DesktopScreen(desktop: Desktop, settings: Settings) {
    val windows by desktop.windows.collectAsStateWithLifecycle()
    val panel by desktop.panel.collectAsStateWithLifecycle()
    var size by remember { mutableStateOf(IntSize.Zero) }
    val backdrop = rememberBackdrop(settings, size)
    val density = LocalDensity.current
    val fullscreen = windows.focused?.mode == WindowMode.FULLSCREEN

    CompositionLocalProvider(LocalBackdrop provides backdrop) {
        BoxWithConstraints(Modifier.fillMaxSize().background(Palette.ink).onSizeChanged { size = it }) {
            val compact = maxWidth < WindowManager.COMPACT_WIDTH.dp
            if (backdrop != null) Image(backdrop.image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            DockLayout(compact, fullscreen, Modifier.windowInsetsPadding(WindowInsets.displayCutout), { Dock(desktop, settings, windows, compact) }) {
                var workspace by remember { mutableStateOf<LayoutCoordinates?>(null) }
                Box(
                    Modifier
                        .fillMaxSize()
                        .onSizeChanged {
                            with(density) { desktop.change { w -> w.resizeWorkspace(Size(it.width.toDp().value, it.height.toDp().value)) } }
                        }
                        .onGloballyPositioned {
                            workspace = it
                            val p = it.positionOnScreen()
                            val left = p.x.roundToInt()
                            val top = p.y.roundToInt()
                            desktop.workspacePx = Rect(left, top, left + it.size.width, top + it.size.height)
                        },
                ) {
                    DesktopSurface(desktop, settings)
                    WindowLayer(desktop, windows, compact, { workspace })
                }
            }
            if (panel != null) {
                Box(Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { desktop.dismissOverlays() } })
            }
            Panels(desktop, settings, panel, compact)
            Menu(desktop)
            PromptLayer(desktop)
            Message(desktop, Modifier.align(Alignment.BottomCenter))
        }
    }
}

/** The dock at the side, or at the bottom of a narrow screen. The rest of the screen is the workspace. */
@Composable
private fun DockLayout(compact: Boolean, workspaceInFront: Boolean, modifier: Modifier, dock: @Composable () -> Unit, workspace: @Composable () -> Unit) =
    Layout({ Box { dock() }; Box { workspace() } }, modifier.fillMaxSize()) { (dockPart, rest), constraints ->
        val d = dockPart.measure(constraints.copy(minWidth = 0, minHeight = 0))
        val width = constraints.maxWidth - if (compact) 0 else d.width
        val height = constraints.maxHeight - if (compact) d.height else 0
        val r = rest.measure(Constraints.fixed(width.coerceAtLeast(0), height.coerceAtLeast(0)))
        layout(constraints.maxWidth, constraints.maxHeight) {
            d.place(0, if (compact) height else 0)
            r.place(if (compact) 0 else d.width, 0, if (workspaceInFront) 1f else 0f)
        }
    }

@Composable
private fun rememberBackdrop(settings: Settings, size: IntSize): Backdrop? {
    val context = LocalContext.current
    // The wallpaper file keeps its name when replaced, so its date is part of the key.
    val file = File(context.filesDir, CUSTOM_WALLPAPER)
    val stamp = if (settings.wallpaper == WallpaperStyle.CUSTOM) file.lastModified() else 0
    return produceState<Backdrop?>(null, settings.wallpaper, stamp, size) {
        if (size.width == 0 || size.height == 0) return@produceState
        value = withContext(Dispatchers.Default) {
            val custom = if (settings.wallpaper == WallpaperStyle.CUSTOM) BitmapFactory.decodeFile(file.path) else null
            renderBackdrop(settings.wallpaper, size.width, size.height, custom)
        }
    }.value
}

@Composable
private fun Menu(desktop: Desktop) {
    val menu by desktop.menu.collectAsStateWithLifecycle()
    val m = menu ?: return
    Box(Modifier.fillMaxSize().pointerInput(m) { detectTapGestures(onPress = { desktop.dismissMenu() }) })
    // Opens at the pointer and shifts just enough to stay on the screen.
    Layout({ MenuCard(m.items, desktop::dismissMenu) }) { measurables, constraints ->
        val p = measurables.single().measure(constraints.copy(minWidth = 0, minHeight = 0))
        val gap = 6.dp.roundToPx()
        layout(constraints.maxWidth, constraints.maxHeight) {
            p.place(
                m.at.x.roundToInt().coerceIn(gap, maxOf(gap, constraints.maxWidth - p.width - gap)),
                m.at.y.roundToInt().coerceIn(gap, maxOf(gap, constraints.maxHeight - p.height - gap)),
            )
        }
    }
}

@Composable
private fun PromptLayer(desktop: Desktop) {
    val prompt by desktop.prompt.collectAsStateWithLifecycle()
    val p = prompt ?: return
    var input by remember(p) { mutableStateOf(p.input.orEmpty()) }
    val usable = p.input == null || input.isNotBlank()
    fun choose(a: PromptAction) {
        desktop.dismissOverlays()
        a.onClick(input.trim())
    }
    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.45f))
            .pointerInput(p) { detectTapGestures { desktop.dismissOverlays() } }
            .imePadding()
            .padding(16.dp),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            Modifier
                .widthIn(max = 420.dp)
                .glass(PanelShape, Palette.raised, 0.95f)
                .border(1.dp, Palette.line, PanelShape)
                .pointerInput(Unit) { detectTapGestures { } }
                .padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Text(p.title, style = Type.title)
            if (p.text != null) Text(p.text, color = Palette.muted)
            if (p.input != null) {
                NxTextField(input, { input = it }, Modifier.fillMaxWidth(), autoFocus = true, preselect = p.preselect) {
                    if (usable) p.actions.last().let(::choose)
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
                NxButton(text(android.R.string.cancel)) { desktop.dismissOverlays() }
                p.actions.forEach { a -> NxButton(a.label, primary = a.primary, danger = a.danger, enabled = usable) { choose(a) } }
            }
        }
    }
}

@Composable
private fun Message(desktop: Desktop, modifier: Modifier) {
    val message by desktop.message.collectAsStateWithLifecycle()
    var shown by remember { mutableStateOf("") }
    LaunchedEffect(message) { message?.let { shown = it } }
    AnimatedVisibility(
        message != null,
        modifier.padding(bottom = 84.dp, start = 16.dp, end = 16.dp),
        enter = fadeIn(tween(140)) + slideInVertically { it / 2 },
        exit = fadeOut(tween(140)) + slideOutVertically { it / 2 },
    ) {
        Text(
            message ?: shown,
            Modifier.glass(PanelShape, Palette.raised, 0.95f).border(1.dp, Palette.line, PanelShape).padding(horizontal = 16.dp, vertical = 10.dp),
        )
    }
}
