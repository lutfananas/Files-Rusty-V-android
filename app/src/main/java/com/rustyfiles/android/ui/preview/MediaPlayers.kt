@file:androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)

package com.rustyfiles.android.ui.preview

import android.graphics.BitmapFactory
import android.net.Uri
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.OpenInNew
import androidx.compose.material.icons.automirrored.rounded.VolumeOff
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.Forward10
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Replay10
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.SkipPrevious
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.compose.ContentFrame
import com.rustyfiles.android.data.FileKind
import com.rustyfiles.android.data.NaturalOrder
import com.rustyfiles.android.ui.components.BarButton
import com.rustyfiles.android.ui.components.BarIcon
import com.rustyfiles.android.ui.components.PillButton
import com.rustyfiles.android.ui.components.glass
import com.rustyfiles.android.ui.components.iosTap
import com.rustyfiles.android.ui.components.liquidGlass
import com.rustyfiles.android.ui.theme.DarkIos
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType
import com.rustyfiles.android.ui.theme.LocalIos
import kotlinx.coroutines.delay
import java.io.File

/** What the player screens show, kept in Compose state and refreshed from the player's events. */
private class PlayerUi {
    var playing by mutableStateOf(false)
    var buffering by mutableStateOf(true)
    var position by mutableLongStateOf(0L)
    var duration by mutableLongStateOf(0L)
    var index by mutableIntStateOf(0)
    var count by mutableIntStateOf(1)
    var error by mutableStateOf<String?>(null)
    var title by mutableStateOf<String?>(null)
    var artist by mutableStateOf<String?>(null)
    var artwork by mutableStateOf<ByteArray?>(null)
    var muted by mutableStateOf(false)

    fun read(p: Player) {
        playing = p.isPlaying
        buffering = p.playbackState == Player.STATE_BUFFERING || p.playbackState == Player.STATE_IDLE && error == null
        position = p.currentPosition.coerceAtLeast(0)
        duration = p.duration.takeIf { it != C.TIME_UNSET && it > 0 } ?: 0L
        index = p.currentMediaItemIndex
        count = p.mediaItemCount
        val m = p.mediaMetadata
        title = m.title?.toString()?.takeIf { it.isNotBlank() }
        artist = (m.artist ?: m.albumArtist ?: m.albumTitle)?.toString()?.takeIf { it.isNotBlank() }
        artwork = m.artworkData
        muted = p.volume == 0f
    }
}

/**
 * A player for [files] that starts with [start] and plays at once, released when it leaves the screen and paused when
 * the app goes to the background (the preview is not a background music player).
 */
@Composable
private fun rememberPlayer(files: List<File>, start: Int, music: Boolean): Pair<ExoPlayer, PlayerUi> {
    val ctx = LocalContext.current
    val ui = remember { PlayerUi() }
    val player = remember(files) {
        ExoPlayer.Builder(ctx)
            .setAudioAttributes(
                AudioAttributes.Builder().setUsage(C.USAGE_MEDIA)
                    .setContentType(if (music) C.AUDIO_CONTENT_TYPE_MUSIC else C.AUDIO_CONTENT_TYPE_MOVIE).build(),
                true,
            )
            .setHandleAudioBecomingNoisy(true)
            .setSeekBackIncrementMs(10_000)
            .setSeekForwardIncrementMs(10_000)
            .build().apply {
                setMediaItems(files.map { MediaItem.fromUri(Uri.fromFile(it)) }, start.coerceIn(0, files.size - 1), 0L)
                prepare()
                playWhenReady = true
            }
    }
    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onEvents(p: Player, events: Player.Events) = ui.read(p)
            override fun onPlayerError(error: PlaybackException) {
                ui.error = when (error.errorCode) {
                    PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED, PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES ->
                        "This phone can't decode this ${if (music) "audio" else "video"} format."
                    PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED, PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED ->
                        "This file can't be played here. It may be damaged, or in a format the built-in player doesn't know."
                    PlaybackException.ERROR_CODE_IO_NO_PERMISSION, PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND ->
                        "This file can't be read."
                    else -> "This file can't be played here."
                }
            }
        }
        player.addListener(listener)
        ui.read(player)
        onDispose {
            player.removeListener(listener)
            player.release()
        }
    }
    val owner = LocalLifecycleOwner.current
    DisposableEffect(owner, player) {
        val o = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_STOP) player.pause() }
        owner.lifecycle.addObserver(o)
        onDispose { owner.lifecycle.removeObserver(o) }
    }
    LaunchedEffect(player) {
        while (true) {
            ui.position = player.currentPosition.coerceAtLeast(0)
            delay(if (ui.playing) 200 else 500)
        }
    }
    val view = LocalView.current
    DisposableEffect(ui.playing) {
        view.keepScreenOn = ui.playing
        onDispose { view.keepScreenOn = false }
    }
    return player to ui
}

internal fun clock(ms: Long): String {
    val s = (ms / 1000).coerceAtLeast(0)
    val h = s / 3600
    val m = (s % 3600) / 60
    val sec = s % 60
    return if (h > 0) "%d:%02d:%02d".format(h, m, sec) else "%d:%02d".format(m, sec)
}

/** The iOS media scrubber: a thin capsule that thickens while dragged; tap or drag to seek. */
@Composable
private fun Scrubber(position: Long, duration: Long, onSeek: (Long) -> Unit, modifier: Modifier = Modifier, color: Color = Ios.colors.label) {
    var drag by remember { mutableStateOf<Float?>(null) }
    val fraction = drag ?: if (duration > 0) (position.toFloat() / duration).coerceIn(0f, 1f) else 0f
    val thick by animateDpAsState(if (drag != null) 10.dp else 6.dp, label = "scrub")
    Column(modifier) {
        BoxWithConstraints(
            Modifier.fillMaxWidth().height(28.dp)
                .pointerInput(duration) {
                    detectTapGestures { o -> if (duration > 0) onSeek((o.x / size.width * duration).toLong().coerceIn(0, duration)) }
                }
                .pointerInput(duration) {
                    detectHorizontalDragGestures(
                        onDragStart = { o -> drag = (o.x / size.width).coerceIn(0f, 1f) },
                        onDragEnd = { drag?.let { if (duration > 0) onSeek((it * duration).toLong()) }; drag = null },
                        onDragCancel = { drag = null },
                    ) { change, _ ->
                        change.consume()
                        drag = (change.position.x / size.width).coerceIn(0f, 1f)
                    }
                },
            contentAlignment = Alignment.CenterStart,
        ) {
            Box(Modifier.fillMaxWidth().height(thick).clip(CircleShape).background(color.copy(alpha = 0.22f)))
            Box(Modifier.width(maxWidth * fraction).height(thick).clip(CircleShape).background(color.copy(alpha = if (drag != null) 1f else 0.85f)))
        }
        Row(Modifier.fillMaxWidth()) {
            val shown = drag?.let { (it * duration).toLong() } ?: position
            Text(clock(shown), style = IosType.caption.copy(fontWeight = FontWeight.SemiBold), color = color.copy(alpha = 0.6f))
            Spacer(Modifier.weight(1f))
            Text(if (duration > 0) "-" + clock(duration - shown) else "--:--", style = IosType.caption.copy(fontWeight = FontWeight.SemiBold), color = color.copy(alpha = 0.6f))
        }
    }
}

@Composable
private fun RoundControl(icon: androidx.compose.ui.graphics.vector.ImageVector, label: String, size: Dp, iconSize: Dp, enabled: Boolean = true, glassy: Boolean = true, onClick: () -> Unit) {
    val c = Ios.colors
    Box(
        (if (glassy) Modifier.liquidGlass(CircleShape) else Modifier).size(size).clip(CircleShape).iosTap(onClick, enabled),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, label, tint = if (enabled) c.label else c.tertiaryLabel, modifier = Modifier.size(iconSize))
    }
}

@Composable
private fun PlaybackError(message: String, file: File, onOpen: (File) -> Unit) {
    val c = Ios.colors
    Column(Modifier.fillMaxSize().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
        Text("Can't Play", style = IosType.title3, color = c.label)
        Spacer(Modifier.height(6.dp))
        Text(message, style = IosType.subhead, color = c.secondaryLabel, textAlign = TextAlign.Center)
        Spacer(Modifier.height(24.dp))
        PillButton("Open With…", icon = Icons.AutoMirrored.Rounded.OpenInNew, modifier = Modifier.width(240.dp)) { onOpen(file) }
    }
}

/**
 * Full-screen video, like Photos on iOS: it plays at once, a tap shows or hides the controls (and the system bars),
 * double-tapping the left or right half skips 10 seconds.
 */
@Composable
fun VideoScreen(file: File, onClose: () -> Unit, onOpen: (File) -> Unit, actions: @Composable () -> Unit) {
    val files = remember(file) { listOf(file) }
    val (player, ui) = rememberPlayer(files, 0, music = false)
    var controls by remember { mutableStateOf(true) }
    var touched by remember { mutableIntStateOf(0) }
    LaunchedEffect(controls, ui.playing, touched) {
        if (controls && ui.playing) {
            delay(3000)
            controls = false
        }
    }
    val view = LocalView.current
    val window = (view.parent as? DialogWindowProvider)?.window
    DisposableEffect(controls, window) {
        window?.let { w ->
            val c = WindowCompat.getInsetsController(w, view)
            c.systemBarsBehavior = androidx.core.view.WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            if (controls) c.show(WindowInsetsCompat.Type.systemBars()) else c.hide(WindowInsetsCompat.Type.systemBars())
        }
        onDispose { }
    }
    CompositionLocalProvider(LocalIos provides DarkIos) {
        val c = Ios.colors
        BoxWithConstraints(
            Modifier.fillMaxSize().background(Color.Black)
                .pointerInput(player) {
                    detectTapGestures(
                        onTap = { controls = !controls; touched++ },
                        onDoubleTap = { o ->
                            if (o.x < size.width / 2) player.seekBack() else player.seekForward()
                            touched++
                        },
                    )
                },
        ) {
            ContentFrame(player, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
            ui.error?.let { msg -> Box(Modifier.fillMaxSize().background(Color.Black)) { PlaybackError(msg, file, onOpen) } }
            if (ui.buffering && ui.error == null && !ui.playing) {
                CircularProgressIndicator(color = Color.White, strokeWidth = 2.dp, modifier = Modifier.align(Alignment.Center).size(36.dp))
            }
            AnimatedVisibility(controls || ui.error != null, enter = fadeIn(), exit = fadeOut(), modifier = Modifier.fillMaxSize()) {
                Box(Modifier.fillMaxSize()) {
                    Box(Modifier.fillMaxWidth().height(140.dp).background(Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.55f), Color.Transparent))))
                    Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(170.dp).background(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.6f)))))
                    Row(
                        Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.statusBars).padding(horizontal = 12.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        BarButton("Done", bold = true, color = c.label) { onClose() }
                        Text(file.name, style = IosType.headline, color = c.label, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center, modifier = Modifier.weight(1f))
                        BarIcon(if (ui.muted) Icons.AutoMirrored.Rounded.VolumeOff else Icons.AutoMirrored.Rounded.VolumeUp, if (ui.muted) "Unmute" else "Mute") {
                            player.volume = if (ui.muted) 1f else 0f
                            touched++
                        }
                    }
                    if (ui.error == null) {
                        Row(Modifier.align(Alignment.Center), horizontalArrangement = Arrangement.spacedBy(28.dp), verticalAlignment = Alignment.CenterVertically) {
                            RoundControl(Icons.Rounded.Replay10, "Back 10 seconds", 56.dp, 30.dp) { player.seekBack(); touched++ }
                            RoundControl(if (ui.playing) Icons.Rounded.Pause else Icons.Rounded.PlayArrow, if (ui.playing) "Pause" else "Play", 78.dp, 44.dp) {
                                if (player.playbackState == Player.STATE_ENDED) player.seekTo(0)
                                if (ui.playing) player.pause() else player.play()
                                touched++
                            }
                            RoundControl(Icons.Rounded.Forward10, "Forward 10 seconds", 56.dp, 30.dp) { player.seekForward(); touched++ }
                        }
                        Column(
                            Modifier.align(Alignment.BottomCenter).fillMaxWidth().windowInsetsPadding(WindowInsets.navigationBars)
                                .padding(horizontal = 16.dp, vertical = 10.dp).widthIn(max = 720.dp),
                        ) {
                            Box(Modifier.fillMaxWidth().liquidGlass(RoundedCornerShape(26.dp)).padding(horizontal = 18.dp, vertical = 8.dp)) {
                                Scrubber(ui.position, ui.duration, { player.seekTo(it); touched++ })
                            }
                            Spacer(Modifier.height(10.dp))
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center) { actions() }
                        }
                    }
                }
            }
        }
    }
}

/** Audio files next to [file] in its folder, in Finder order, so Next and Previous walk the folder like an album. */
internal fun audioQueue(file: File): Pair<List<File>, Int> {
    val siblings = file.parentFile?.listFiles { f -> f.isFile && !f.isHidden && FileKind.of(f.name) == FileKind.Audio }
        ?.sortedWith { a, b -> NaturalOrder.compare(a.name, b.name) }
        ?.take(500)
        .orEmpty()
    val i = siblings.indexOfFirst { it.absolutePath == file.absolutePath }
    return if (i < 0) listOf(file) to 0 else siblings to i
}

/** Now Playing, as in Music on iOS: artwork, title and artist, the scrubber and the transport. */
@Composable
fun AudioPlayer(file: File, onOpen: (File) -> Unit) {
    val c = Ios.colors
    val (files, start) = remember(file) { audioQueue(file) }
    val (player, ui) = rememberPlayer(files, start, music = true)
    val current = files.getOrNull(ui.index) ?: file
    ui.error?.let { msg ->
        PlaybackError(msg, current, onOpen)
        return
    }
    val art = remember(ui.artwork) { ui.artwork?.let { runCatching { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() }.getOrNull() } }
    val big by animateDpAsState(if (ui.playing) 0.dp else 26.dp, label = "art")
    Column(
        Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(androidx.compose.foundation.layout.WindowInsetsSides.Horizontal))
            .padding(horizontal = 28.dp, vertical = 16.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Box(Modifier.weight(1f, fill = false).widthIn(max = 340.dp).aspectRatio(1f).padding(big), contentAlignment = Alignment.Center) {
            val shape = RoundedCornerShape(22.dp)
            if (art != null) {
                Image(art, null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize().shadow(24.dp, shape).clip(shape))
            } else {
                Box(
                    Modifier.fillMaxSize().shadow(24.dp, shape).clip(shape).background(Brush.linearGradient(listOf(c.tint, c.indigo, c.pink))),
                    contentAlignment = Alignment.Center,
                ) { Icon(Icons.Rounded.MusicNote, null, tint = Color.White.copy(alpha = 0.92f), modifier = Modifier.size(96.dp)) }
            }
        }
        Spacer(Modifier.height(28.dp))
        Column(Modifier.widthIn(max = 520.dp).fillMaxWidth()) {
            Text(ui.title ?: current.nameWithoutExtension, style = IosType.title3.copy(fontWeight = FontWeight.Bold), color = c.label, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(ui.artist ?: "Unknown Artist", style = IosType.title3.copy(fontWeight = FontWeight.Normal), color = c.secondaryLabel, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.height(18.dp))
            Scrubber(ui.position, ui.duration, { player.seekTo(it) })
            Spacer(Modifier.height(14.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly, verticalAlignment = Alignment.CenterVertically) {
                RoundControl(Icons.Rounded.SkipPrevious, "Previous", 64.dp, 40.dp, glassy = false) {
                    if (player.currentPosition > 3000 || !player.hasPreviousMediaItem()) player.seekTo(0) else player.seekToPreviousMediaItem()
                }
                RoundControl(if (ui.playing) Icons.Rounded.Pause else Icons.Rounded.PlayArrow, if (ui.playing) "Pause" else "Play", 80.dp, 54.dp) {
                    if (player.playbackState == Player.STATE_ENDED) player.seekTo(0)
                    if (ui.playing) player.pause() else player.play()
                }
                RoundControl(Icons.Rounded.SkipNext, "Next", 64.dp, 40.dp, enabled = ui.index < ui.count - 1, glassy = false) { player.seekToNextMediaItem() }
            }
            Spacer(Modifier.height(10.dp))
            Text(
                if (ui.count > 1) "${ui.index + 1} of ${ui.count} in “${file.parentFile?.name ?: ""}”" else " ",
                style = IosType.footnote, color = c.tertiaryLabel, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth(),
            )
        }
    }
}

/** A glass capsule of actions for the bottom of the video screen. */
@Composable
fun VideoActions(content: @Composable () -> Unit) {
    Row(Modifier.glass(CircleShape).padding(horizontal = 6.dp), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        CompositionLocalProvider(com.rustyfiles.android.ui.components.LocalGlassGroup provides true) { content() }
    }
}
