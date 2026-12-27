package dev.nexus.desktop.data

import android.content.ComponentName
import android.content.Context
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Handler
import android.os.Looper
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.stateIn

data class NowPlaying(val packageName: String, val title: String, val artist: String, val art: ImageBitmap?, val playing: Boolean)

/** What any app is playing. Android shares this only with apps that may read notifications. */
class MediaRepository(private val context: Context, scope: CoroutineScope) {
    private val manager = context.getSystemService(MediaSessionManager::class.java)
    private var controller: MediaController? = null

    @OptIn(ExperimentalCoroutinesApi::class)
    val now: StateFlow<NowPlaying?> = NotificationListener.connected
        .flatMapLatest { if (it) observe() else flowOf(null) }
        .stateIn(scope, SharingStarted.WhileSubscribed(2_000), null)

    fun toggle() {
        val c = controller ?: return
        if (c.isPlaying) c.transportControls.pause() else c.transportControls.play()
    }

    fun next() = controller?.transportControls?.skipToNext()

    fun previous() = controller?.transportControls?.skipToPrevious()

    private val MediaController.isPlaying get() = playbackState?.state == PlaybackState.STATE_PLAYING

    private fun observe(): Flow<NowPlaying?> = callbackFlow {
        val handler = Handler(Looper.getMainLooper())
        val listener = ComponentName(context, NotificationListener::class.java)
        val callback = object : MediaController.Callback() {
            override fun onPlaybackStateChanged(state: PlaybackState?) = publish()
            override fun onMetadataChanged(metadata: MediaMetadata?) = publish()
            private fun publish() {
                trySend(controller?.let(::read))
            }
        }

        fun choose(sessions: List<MediaController>) {
            val next = sessions.find { it.isPlaying } ?: sessions.firstOrNull()
            if (next?.sessionToken != controller?.sessionToken) {
                controller?.unregisterCallback(callback)
                controller = next
                next?.registerCallback(callback, handler)
            }
            trySend(controller?.let(::read))
        }

        val changes = MediaSessionManager.OnActiveSessionsChangedListener { choose(it.orEmpty()) }
        try {
            manager.addOnActiveSessionsChangedListener(changes, listener, handler)
            choose(manager.getActiveSessions(listener))
        } catch (_: SecurityException) {
            // Access was withdrawn a moment ago.
            trySend(null)
        }
        awaitClose {
            manager.removeOnActiveSessionsChangedListener(changes)
            controller?.unregisterCallback(callback)
            controller = null
        }
    }

    private fun read(c: MediaController): NowPlaying? {
        val m = c.metadata ?: return null
        val title = m.getText(MediaMetadata.METADATA_KEY_DISPLAY_TITLE) ?: m.getText(MediaMetadata.METADATA_KEY_TITLE) ?: return null
        val artist = m.getText(MediaMetadata.METADATA_KEY_ARTIST) ?: m.getText(MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE)
        val art = m.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART) ?: m.getBitmap(MediaMetadata.METADATA_KEY_ART) ?: m.getBitmap(MediaMetadata.METADATA_KEY_DISPLAY_ICON)
        return NowPlaying(c.packageName, title.toString(), artist?.toString().orEmpty(), art?.asImageBitmap(), c.isPlaying)
    }
}
