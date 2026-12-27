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
import dev.nexus.desktop.data.isDocument
import java.io.File

/**
 * Starts other apps directly on the display that shows the desktop, for when [AppWindows] has no
 * window host. Android then decides how they appear: in a window of its own where the display has
 * free-form windows and [Rect] bounds are given, and full screen everywhere else.
 */
class AppLauncher {
    /** Returns false when Android refused. */
    fun launch(host: Activity, app: AppEntry, bounds: Rect, split: Boolean = false): Boolean = attempt {
        if (split) {
            host.startActivity(launchIntent(app).addFlags(Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT), options(host, null).toBundle())
        } else {
            host.getSystemService(LauncherApps::class.java).startMainActivity(app.component, app.user, null, options(host, bounds).toBundle())
        }
    }

    fun launchIntent(app: AppEntry): Intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        .setComponent(app.component).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    fun start(host: Activity, intent: Intent, bounds: Rect? = null): Boolean = attempt {
        host.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), options(host, bounds).toBundle())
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
