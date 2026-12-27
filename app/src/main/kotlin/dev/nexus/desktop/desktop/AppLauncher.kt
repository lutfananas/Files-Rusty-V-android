package dev.nexus.desktop.desktop

import android.app.Activity
import android.app.ActivityManager
import android.app.ActivityOptions
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.LauncherApps
import android.graphics.Rect
import android.net.Uri
import android.os.Build
import android.view.Display
import androidx.core.content.FileProvider
import dev.nexus.desktop.data.AppEntry
import dev.nexus.desktop.data.RootTools
import dev.nexus.desktop.data.SettingsStore
import dev.nexus.desktop.data.isDocument
import java.io.File

/**
 * Starts other apps on the display that shows the desktop.
 *
 * An ordinary app may only ask for a window by passing launch bounds. Android honours that where
 * free-form windows are supported (Android 17 desktop mode, or after "Floating windows" was enabled
 * with root) and opens the app full screen everywhere else. Root mode can insist on a window.
 */
class AppLauncher(private val settings: SettingsStore, private val root: RootTools) {
    /** Returns false when Android refused. */
    suspend fun launch(host: Activity, app: AppEntry, bounds: Rect, split: Boolean = false): Boolean {
        val wantWindow = settings.current.windowedApps && !split
        if (wantWindow && settings.current.rootMode && root.launchWindowed(app.component, host.displayId)) return true
        return attempt {
            if (split) {
                val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setComponent(app.component)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT)
                host.startActivity(intent, options(host, null).toBundle())
            } else {
                host.getSystemService(LauncherApps::class.java)
                    .startMainActivity(app.component, app.user, null, options(host, bounds.takeIf { wantWindow }).toBundle())
            }
        }
    }

    fun start(host: Activity, intent: Intent, bounds: Rect? = null): Boolean = attempt {
        host.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), options(host, bounds?.takeIf { settings.current.windowedApps }).toBundle())
    }

    fun send(host: Activity, pending: PendingIntent): Boolean = attempt {
        val o = options(host, null)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            // The user just clicked the notification, so the app behind it may come to the front.
            @Suppress("DEPRECATION")
            o.setPendingIntentBackgroundActivityStartMode(ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED)
        }
        pending.send(host, 0, null, null, null, null, o.toBundle())
    }

    fun viewIntent(host: Activity, path: String, mime: String): Intent = Intent(Intent.ACTION_VIEW)
        .setDataAndType(shareUri(host, path), mime)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)

    fun shareUri(host: Activity, path: String): Uri =
        if (isDocument(path)) Uri.parse(path) else FileProvider.getUriForFile(host, "${host.packageName}.files", File(path))

    fun canMoveTo(host: Activity, display: Int): Boolean = host.getSystemService(ActivityManager::class.java)
        .isActivityStartAllowedOnDisplay(host, display, Intent(host, host.javaClass))

    fun moveTo(host: Activity, display: Int): Boolean = attempt {
        host.startActivity(
            Intent(host, host.javaClass).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            ActivityOptions.makeBasic().setLaunchDisplayId(display).toBundle(),
        )
    }

    private fun options(host: Activity, bounds: Rect?) = ActivityOptions.makeBasic().apply {
        if (host.displayId != Display.DEFAULT_DISPLAY) launchDisplayId = host.displayId
        if (bounds != null) launchBounds = bounds
    }

    private inline fun attempt(block: () -> Unit): Boolean = try {
        block()
        true
    } catch (e: ActivityNotFoundException) {
        false
    } catch (e: SecurityException) {
        false
    } catch (e: PendingIntent.CanceledException) {
        false
    }
}

val Activity.displayId get() = display?.displayId ?: Display.DEFAULT_DISPLAY
