package dev.nexus.desktop

import android.app.Application
import android.content.Context
import dev.nexus.desktop.data.AppWindows
import dev.nexus.desktop.data.AppsRepository
import dev.nexus.desktop.data.CrashGuard
import dev.nexus.desktop.data.DisplaysRepository
import dev.nexus.desktop.data.FileIndex
import dev.nexus.desktop.data.FileTasks
import dev.nexus.desktop.data.FilesRepository
import dev.nexus.desktop.data.MediaRepository
import dev.nexus.desktop.data.RootShell
import dev.nexus.desktop.data.RootTools
import dev.nexus.desktop.data.SessionStore
import dev.nexus.desktop.data.SettingsStore
import dev.nexus.desktop.data.SystemRepository
import dev.nexus.desktop.data.Thumbnails
import dev.nexus.desktop.desktop.Desktop
import dev.nexus.engine.Engine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.SupervisorJob
import java.io.File

class NexusApp : Application() {
    val container by lazy { Container(this) }

    override fun onCreate() {
        super.onCreate()
        container.crashes.install()
    }
}

val Context.container get() = (applicationContext as NexusApp).container

/**
 * Dependency injection by hand: every class receives what it needs through its constructor, and this
 * is the one place that knows the whole graph.
 */
class Container(context: Context) {
    /** For text resources outside the interface. */
    val strings: Context = context
    private val scope = MainScope()
    private val io = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    val crashes = CrashGuard(context)
    val engine = Engine()
    val settings = SettingsStore(context, scope, io)
    val root = RootTools(context, RootShell())
    val apps = AppsRepository(context, scope, engine)
    val files = FilesRepository(context, scope, engine)
    val tasks = FileTasks(scope) { desktop.report(it) }
    val index = FileIndex(engine, scope, files.home, File(context.filesDir, "index.bin")) { files.hasFullAccess }
    val system = SystemRepository(context, scope, engine, root, settings)
    val media = MediaRepository(context, scope)
    val thumbnails = Thumbnails(context)
    val displays = DisplaysRepository(context, scope)
    val appWindows = AppWindows(scope, root, settings)
    val desktop: Desktop by lazy { Desktop(context, this, scope, SessionStore(context, io)) }
}
