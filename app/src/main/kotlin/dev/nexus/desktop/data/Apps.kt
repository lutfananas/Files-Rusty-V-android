package dev.nexus.desktop.data

import android.content.ComponentName
import android.content.Context
import android.content.pm.ActivityInfo
import android.content.pm.ApplicationInfo
import android.content.pm.LauncherActivityInfo
import android.content.pm.LauncherApps
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.AdaptiveIconDrawable
import android.graphics.drawable.Drawable
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.os.UserHandle
import android.util.LruCache
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import dev.nexus.engine.Engine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.withContext
import java.text.Collator

enum class AppCategory { SOCIAL, PRODUCTIVITY, MEDIA, GAMES, MAPS, NEWS, SYSTEM, OTHER }

data class AppEntry(
    /** Stable id: the flattened component. */
    val key: String,
    val label: String,
    val packageName: String,
    val category: AppCategory,
    val system: Boolean,
    val component: ComponentName,
    val user: UserHandle,
)

/** Every launchable app of the current user, kept up to date while the desktop is running. */
class AppsRepository(private val context: Context, scope: CoroutineScope, private val engine: Engine) {
    private val launcher = context.getSystemService(LauncherApps::class.java)
    private val icons = LruCache<String, ImageBitmap>(300)

    val apps: StateFlow<List<AppEntry>> = callbackFlow {
        val callback = object : LauncherApps.Callback() {
            private fun changed(pkg: String?) {
                icons.snapshot().keys.filter { pkg == null || it.startsWith("$pkg/") }.forEach(icons::remove)
                trySend(Unit)
            }

            override fun onPackageAdded(p: String, u: UserHandle) = changed(p)
            override fun onPackageRemoved(p: String, u: UserHandle) = changed(p)
            override fun onPackageChanged(p: String, u: UserHandle) = changed(p)
            override fun onPackagesAvailable(p: Array<String>, u: UserHandle, r: Boolean) = changed(null)
            override fun onPackagesUnavailable(p: Array<String>, u: UserHandle, r: Boolean) = changed(null)
        }
        launcher.registerCallback(callback, Handler(Looper.getMainLooper()))
        trySend(Unit)
        awaitClose { launcher.unregisterCallback(callback) }
    }.conflate().map { load() }.flowOn(Dispatchers.IO).stateIn(scope, SharingStarted.Eagerly, emptyList())

    fun find(key: String) = apps.value.find { it.key == key }

    /** Made for a screen on its side, as most games are. */
    fun isWide(app: AppEntry): Boolean = try {
        context.packageManager.getActivityInfo(app.component, 0).screenOrientation in setOf(
            ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE,
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE,
            ActivityInfo.SCREEN_ORIENTATION_USER_LANDSCAPE,
            ActivityInfo.SCREEN_ORIENTATION_REVERSE_LANDSCAPE,
        )
    } catch (_: PackageManager.NameNotFoundException) {
        false
    }

    private fun load(): List<AppEntry> {
        val order = Collator.getInstance()
        return launcher.getActivityList(null, Process.myUserHandle())
            .filter { it.componentName.packageName != context.packageName }
            .map { it.toEntry() }
            .distinctBy { it.key }
            .sortedWith { a, b -> order.compare(a.label, b.label) }
    }

    private fun LauncherActivityInfo.toEntry(): AppEntry {
        val system = applicationInfo.flags and ApplicationInfo.FLAG_SYSTEM != 0
        return AppEntry(
            key = componentName.flattenToString(),
            label = label.toString(),
            packageName = componentName.packageName,
            category = when (applicationInfo.category) {
                ApplicationInfo.CATEGORY_SOCIAL -> AppCategory.SOCIAL
                ApplicationInfo.CATEGORY_PRODUCTIVITY -> AppCategory.PRODUCTIVITY
                ApplicationInfo.CATEGORY_AUDIO, ApplicationInfo.CATEGORY_VIDEO, ApplicationInfo.CATEGORY_IMAGE -> AppCategory.MEDIA
                ApplicationInfo.CATEGORY_GAME -> AppCategory.GAMES
                ApplicationInfo.CATEGORY_MAPS -> AppCategory.MAPS
                ApplicationInfo.CATEGORY_NEWS -> AppCategory.NEWS
                else -> if (system) AppCategory.SYSTEM else AppCategory.OTHER
            },
            system = system,
            component = componentName,
            user = user,
        )
    }

    suspend fun icon(app: AppEntry): ImageBitmap? = icons[app.key] ?: withContext(Dispatchers.IO) {
        runCatching {
            launcher.getActivityList(app.packageName, app.user)
                .first { it.componentName == app.component }
                .getIcon(0).toSquare().asImageBitmap()
        }.getOrNull()?.also { icons.put(app.key, it) }
    }

    /** Fills the whole square, so that every icon gets the same outline when it is drawn. */
    private fun Drawable.toSquare(): Bitmap {
        val bitmap = Bitmap.createBitmap(ICON_PX, ICON_PX, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        if (this is AdaptiveIconDrawable) {
            // The layers reach a quarter of the visible size beyond every edge.
            val more = ICON_PX / 4
            for (layer in listOfNotNull(background, foreground)) {
                layer.setBounds(-more, -more, ICON_PX + more, ICON_PX + more)
                layer.draw(canvas)
            }
        } else {
            canvas.drawColor(android.graphics.Color.WHITE)
            val gap = ICON_PX / 8
            setBounds(gap, gap, ICON_PX - gap, ICON_PX - gap)
            draw(canvas)
        }
        return bitmap
    }

    suspend fun search(query: String): List<AppEntry> {
        val all = apps.value
        return if (query.isBlank()) all else engine.rank(query, all.map { it.label }).map { all[it] }
    }

    private companion object {
        const val ICON_PX = 192
    }
}
