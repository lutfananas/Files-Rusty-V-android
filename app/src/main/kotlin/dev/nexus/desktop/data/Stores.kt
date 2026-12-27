package dev.nexus.desktop.data

import android.content.Context
import androidx.datastore.core.CorruptionException
import androidx.datastore.core.DataStore
import androidx.datastore.core.DataStoreFactory
import androidx.datastore.core.Serializer
import androidx.datastore.core.handlers.ReplaceFileCorruptionHandler
import androidx.datastore.dataStoreFile
import dev.nexus.desktop.ui.Accent
import dev.nexus.desktop.ui.WallpaperStyle
import dev.nexus.engine.SortKey
import dev.nexus.windowing.WindowManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json
import kotlinx.serialization.serializer
import java.io.InputStream
import java.io.OutputStream

@Serializable
enum class Orientation { AUTO, LANDSCAPE }

/** Shortcut on the desktop: [target] is an app key or, with the prefix [FILE], a path. */
@Serializable
data class DesktopItem(val target: String, val column: Int, val row: Int) {
    companion object {
        const val FILE = "file:"
    }
}

@Serializable
data class Settings(
    val wallpaper: WallpaperStyle = WallpaperStyle.STRATA,
    val accent: Accent = Accent.BRASS,
    /** Zero picks a scale that suits the screen. */
    val uiScale: Float = 0f,
    val orientation: Orientation = Orientation.AUTO,
    val showWidgets: Boolean = true,
    val restoreWindows: Boolean = true,
    /** Ask Android to open other apps in floating windows, where the system can. */
    val windowedApps: Boolean = true,
    val rootMode: Boolean = false,
    val pinned: List<String> = listOf("nexus:FILES", "nexus:APPS", "nexus:MONITOR", "nexus:CONNECT"),
    val desktop: List<DesktopItem> = listOf(
        DesktopItem("nexus:FILES", 0, 0),
        DesktopItem("nexus:APPS", 0, 1),
        DesktopItem("nexus:CONNECT", 0, 2),
    ),
    val favorites: Set<String> = emptySet(),
    /** App keys, latest first. */
    val recents: List<String> = emptyList(),
    val showHidden: Boolean = false,
    val sort: SortKey = SortKey.NAME,
    val sortDescending: Boolean = false,
    val filesAsGrid: Boolean = false,
)

private class JsonSerializer<T>(override val defaultValue: T, private val serializer: KSerializer<T>) : Serializer<T> {
    private val json = Json { ignoreUnknownKeys = true; coerceInputValues = true }

    override suspend fun readFrom(input: InputStream): T = try {
        json.decodeFromString(serializer, input.readBytes().decodeToString())
    } catch (e: SerializationException) {
        throw CorruptionException("Unreadable settings", e)
    }

    override suspend fun writeTo(t: T, output: OutputStream) = output.write(json.encodeToString(serializer, t).encodeToByteArray())
}

private inline fun <reified T> jsonStore(context: Context, scope: CoroutineScope, file: String, default: T): DataStore<T> =
    DataStoreFactory.create(
        JsonSerializer(default, serializer()),
        // A damaged file resets the preferences instead of locking the user out of the desktop.
        ReplaceFileCorruptionHandler { default },
        scope = scope,
    ) { context.dataStoreFile(file) }

class SettingsStore(context: Context, private val scope: CoroutineScope, io: CoroutineScope) {
    private val store = jsonStore(context, io, "settings.json", Settings())

    /** Null until loaded, so the desktop never flashes default settings. */
    val state: StateFlow<Settings?> = store.data.stateIn(scope, SharingStarted.Eagerly, null)
    val current get() = state.value ?: Settings()

    fun update(change: (Settings) -> Settings) {
        scope.launch { store.updateData(change) }
    }
}

/** Remembers the open windows across process death. */
class SessionStore(context: Context, io: CoroutineScope) {
    private val store = jsonStore(context, io, "session.json", WindowManager())
    val data: Flow<WindowManager> = store.data

    suspend fun save(state: WindowManager) {
        store.updateData { state }
    }
}
