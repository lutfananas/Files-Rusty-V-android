package dev.nexus.desktop.desktop

import android.app.Activity
import android.app.ActivityOptions
import android.app.PendingIntent
import android.app.role.RoleManager
import android.content.Context
import android.content.Intent
import android.graphics.Rect
import android.os.Build
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.webkit.MimeTypeMap
import androidx.annotation.StringRes
import androidx.compose.ui.geometry.Offset
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.ViewModelStoreOwner
import dev.nexus.desktop.Container
import dev.nexus.desktop.R
import dev.nexus.desktop.data.AppWindows
import dev.nexus.desktop.data.DesktopItem
import dev.nexus.desktop.data.SessionStore
import dev.nexus.desktop.data.isDocument
import dev.nexus.desktop.ui.MenuItem
import dev.nexus.engine.EngineError
import dev.nexus.engine.EngineException
import dev.nexus.engine.FileEntry
import dev.nexus.engine.FileKind
import dev.nexus.windowing.Size
import dev.nexus.windowing.WindowManager
import dev.nexus.windowing.WindowMode
import dev.nexus.windowing.WindowSpec
import dev.nexus.windowing.WindowState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

enum class Panel { START, CONTROL, CALENDAR, SWITCHER }

data class OpenMenu(val items: List<MenuItem?>, val at: Offset)

/** A question in front of everything. With [input] it asks for a name. */
data class Prompt(
    val title: String,
    val text: String? = null,
    val input: String? = null,
    /** Characters of [input] selected at first; useful to keep a file extension. */
    val preselect: Int = 0,
    val actions: List<PromptAction>,
)

data class PromptAction(val label: String, val primary: Boolean = false, val danger: Boolean = false, val onClick: (String) -> Unit)

/** Files on the internal clipboard. */
data class FileClip(val entries: List<FileEntry>, val cut: Boolean)

/**
 * State and actions of the whole desktop. It outlives the activity, so windows keep their content
 * when the desktop moves from the phone to another display. Main thread only.
 */
@OptIn(FlowPreview::class)
class Desktop(
    private val context: Context,
    private val container: Container,
    private val scope: CoroutineScope,
    session: SessionStore,
) {
    private val launcher = AppLauncher()
    private val appWindows = container.appWindows
    private val wm = MutableStateFlow(WindowManager())
    private val panelState = MutableStateFlow<Panel?>(null)
    private val menuState = MutableStateFlow<OpenMenu?>(null)
    private val promptState = MutableStateFlow<Prompt?>(null)
    private val messageState = MutableStateFlow<String?>(null)
    private val displayState = MutableStateFlow(0)
    private val stores = mutableMapOf<Int, ViewModelStore>()
    private val keyHandlers = mutableMapOf<Int, (KeyEvent) -> Boolean>()
    private val closeGuards = mutableMapOf<Int, () -> Boolean>()
    private val textFields = mutableSetOf<Any>()
    private var host: Activity? = null

    /** The user knows for this session that apps without a window host cover the desktop. */
    private var fullScreenAccepted = false

    /** Screen area for windows of other apps, in pixels of the current display. */
    var workspacePx = Rect()

    val windows: StateFlow<WindowManager> = wm
    val panel: StateFlow<Panel?> = panelState
    val menu: StateFlow<OpenMenu?> = menuState
    val prompt: StateFlow<Prompt?> = promptState
    val message: StateFlow<String?> = messageState

    /** Id of the display that shows the desktop. */
    val display: StateFlow<Int> = displayState
    val clip = MutableStateFlow<FileClip?>(null)

    /** Bumped whenever the desktop returns to the front, to re-read permissions granted elsewhere. */
    val resumes = MutableStateFlow(0)

    init {
        appWindows.listener = object : AppWindows.Listener {
            override fun onAppChanged(window: Int, packageName: String) = nameWindow(window, packageName)

            override fun onAppClosed(window: Int, started: Boolean) {
                if (!started) say(R.string.launch_failed)
                forceClose(window)
            }
        }
        scope.launch {
            val restore = container.settings.state.filterNotNull().first().restoreWindows && !container.crashes.safeMode
            if (restore) {
                val saved = session.data.first()
                // Windows opened while loading win; the workspace is known only to the live state.
                wm.update { live ->
                    if (live.windows.isNotEmpty()) live
                    else saved.copy(windows = saved.windows.filter { InternalApp.ofName(it.app) != null }).resizeWorkspace(live.workspace)
                }
            }
            wm.drop(1).debounce(800).collect(session::save)
        }
    }

    // region Activity

    fun attach(activity: Activity) {
        host = activity
        displayState.value = activity.displayId
        container.files.refreshPlaces()
        resumes.update { it + 1 }
    }

    fun detach(activity: Activity) {
        if (host == activity) host = null
    }

    fun isHomeApp() = context.getSystemService(RoleManager::class.java).isRoleHeld(RoleManager.ROLE_HOME)

    fun onHome() = if (menuState.value != null || panelState.value != null) dismissOverlays() else toggle(Panel.START)

    /** Returns false when there was nothing to go back from. */
    fun back(): Boolean {
        if (promptState.value != null || menuState.value != null || panelState.value != null) {
            dismissOverlays()
            return true
        }
        val focused = wm.value.focused ?: return false
        if (focused.internal == null) {
            sendBack(focused.id)
            return true
        }
        if (keyHandlers[focused.id]?.invoke(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK)) != true) {
            if (focused.mode == WindowMode.FULLSCREEN) toggleFullscreen(focused.id) else minimize(focused.id)
        }
        return true
    }

    // endregion
    // region Windows

    fun open(app: InternalApp, argument: String? = null, title: String? = null) {
        dismissOverlays()
        val existing = wm.value.windows.find { it.app == app.name && (app.single || (argument != null && it.argument == argument)) }
        if (existing != null) return focus(existing.id)
        wm.update { it.open(WindowSpec(app.name, title ?: context.getString(app.label), argument, app.size, app.minSize)) }
    }

    fun focus(id: Int) = wm.update { it.focus(id) }

    fun close(id: Int) {
        if (closeGuards[id]?.invoke() != false) forceClose(id)
    }

    fun forceClose(id: Int) {
        wm.value.find(id)?.takeIf { it.internal == null }?.let { w ->
            appWindows.close(id)
            // An app opens again at the size it was given.
            val size = Size(w.bounds.width, w.bounds.height)
            if (!w.app.startsWith(OTHER) && size != container.settings.current.appSizes[w.app]) {
                container.settings.update { it.copy(appSizes = it.appSizes + (w.app to size)) }
            }
        }
        wm.update { it.close(id) }
        keyHandlers -= id
        closeGuards -= id
        stores.remove(id)?.clear()
    }

    fun minimize(id: Int) = wm.update { it.minimize(id) }

    fun toggleMaximize(id: Int) = wm.update { it.toggleMaximize(id) }

    fun toggleFullscreen(id: Int) = wm.update { it.toggleFullscreen(id) }

    fun snap(id: Int, mode: WindowMode) = wm.update { it.setMode(id, mode).focus(id) }

    fun showDesktop() = wm.update { it.toggleDesktop() }

    fun change(block: (WindowManager) -> WindowManager) = wm.update(block)

    fun setContent(id: Int, title: String, argument: String?) = wm.update { it.setContent(id, title, argument) }

    /** View models live exactly as long as their window. */
    fun storeOwner(id: Int) = object : ViewModelStoreOwner {
        override val viewModelStore = stores.getOrPut(id) { ViewModelStore() }
    }

    fun setKeyHandler(id: Int, handler: ((KeyEvent) -> Boolean)?) {
        if (handler == null) keyHandlers -= id else keyHandlers[id] = handler
    }

    /** [guard] may return false to keep the window open, for example to ask about unsaved text. */
    fun setCloseGuard(id: Int, guard: (() -> Boolean)?) {
        if (guard == null) closeGuards -= id else closeGuards[id] = guard
    }

    // endregion
    // region Launching

    fun activate(key: String) {
        val mine = wm.value.windows.filter { it.key == key }
        val focused = wm.value.focused
        if (mine.isEmpty()) return launch(key)
        dismissOverlays()
        // A second click minimises, and a group is cycled through.
        if (focused?.key == key && mine.size == 1) minimize(focused.id)
        else focus((mine.firstOrNull { !it.minimized && it.id != focused?.id } ?: mine.first()).id)
    }

    fun launch(key: String) {
        InternalApp.ofKey(key)?.let { return open(it) }
        val app = container.apps.find(key) ?: return say(R.string.app_missing)
        dismissOverlays()
        wm.value.windows.find { it.app == key }?.let { return focus(it.id) }
        inWindow(app.label, pendingOf(launcher.launchIntent(app)), key) { host -> launcher.launch(host, app, externalBounds()) }
    }

    /** On the phone screen: Android's own split view, with NEXUS in the other half. */
    fun launchSplit(key: String) {
        val app = container.apps.find(key) ?: return say(R.string.app_missing)
        val activity = host ?: return
        dismissOverlays()
        if (!launcher.launch(activity, app, externalBounds(), split = true)) say(R.string.launch_failed)
    }

    fun start(intent: Intent, title: String? = null) {
        dismissOverlays()
        val packageName = intent.`package` ?: intent.resolveActivity(context.packageManager)?.packageName
        inWindow(title, pendingOf(intent), keyOf(packageName)) { launcher.start(it, intent) }
    }

    fun send(pending: PendingIntent) {
        dismissOverlays()
        inWindow(null, pending, keyOf(pending.creatorPackage)) { launcher.send(it, pending) }
    }

    /**
     * Opens another app in a window of the desktop. Without a window host only [direct] is left,
     * which covers the desktop, so the user is told first how to get windows and how to come back.
     */
    private fun inWindow(title: String?, pending: PendingIntent, key: String?, direct: (Activity) -> Boolean) {
        scope.launch {
            if (appWindows.ready()) return@launch openWindow(title, pending, key)
            fun fullScreen() {
                val activity = host ?: return
                if (!direct(activity)) say(R.string.launch_failed)
            }
            if (fullScreenAccepted) return@launch fullScreen()
            ask(
                Prompt(
                    context.getString(R.string.no_host_title),
                    context.getString(if (container.settings.current.rootMode) R.string.no_host_root else R.string.no_host_text),
                    actions = listOf(
                        PromptAction(context.getString(R.string.no_host_how)) { open(InternalApp.CONNECT) },
                        PromptAction(context.getString(R.string.no_host_continue), primary = true) {
                            fullScreenAccepted = true
                            fullScreen()
                        },
                    ),
                ),
            )
        }
    }

    private fun openWindow(title: String?, pending: PendingIntent, key: String?) {
        val existing = key?.let { k -> wm.value.windows.find { it.app == k } }
        if (existing != null) {
            appWindows.launch(existing.id, pending)
            return focus(existing.id)
        }
        val app = key?.let(container.apps::find)
        val name = title ?: app?.label ?: context.getString(R.string.app_window)
        val id = wm.value.nextId
        val size = key?.let { container.settings.current.appSizes[it] } ?: if (app != null && container.apps.isWide(app)) APP_WIDE_SIZE else APP_SIZE
        // Registered first: the window may be drawn as soon as it is part of the state.
        appWindows.register(id, pending)
        wm.update { it.open(WindowSpec(key ?: "$OTHER$id", name, null, size, APP_MIN_SIZE)) }
    }

    /** A window opened for a file or a system page learns only now which app answered. */
    private fun nameWindow(id: Int, packageName: String) {
        val w = wm.value.find(id)?.takeIf { it.app.startsWith(OTHER) } ?: return
        val app = container.apps.apps.value.find { it.packageName == packageName } ?: return
        wm.update { it.setApp(w.id, app.key, app.label) }
    }

    private fun keyOf(packageName: String?) = packageName?.let { p -> container.apps.apps.value.find { it.packageName == p }?.key }

    /** The window host sends it, which counts as a start from the background unless it is allowed here. */
    private fun pendingOf(intent: Intent): PendingIntent {
        val options = ActivityOptions.makeBasic()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            @Suppress("DEPRECATION")
            options.setPendingIntentCreatorBackgroundActivityStartMode(ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED)
        }
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_ONE_SHOT
        return PendingIntent.getActivity(context, requests++, Intent(intent).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), flags, options.toBundle())
    }

    fun sendBack(id: Int) = listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP).forEach { action ->
        val now = SystemClock.uptimeMillis()
        appWindows.send(id, KeyEvent(now, now, action, KeyEvent.KEYCODE_BACK, 0, 0, KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, InputDevice.SOURCE_KEYBOARD))
    }

    fun canMoveTo(display: Int) = host?.let { launcher.canMoveTo(it, display) } == true

    fun moveTo(display: Int) {
        val activity = host ?: return
        if (!launcher.moveTo(activity, display)) say(R.string.display_refused)
    }

    /** Opens a file here when NEXUS has a viewer for it, and in another app otherwise. */
    fun openFile(file: FileEntry) = when {
        file.isDir -> open(InternalApp.FILES, file.path, file.name)
        file.kind == FileKind.IMAGE && !file.name.endsWith(".svg", true) || file.name.endsWith(".pdf", true) ->
            open(InternalApp.VIEWER, file.path, file.name)
        !isDocument(file.path) && isText(file) -> open(InternalApp.EDITOR, file.path, file.name)
        else -> openElsewhere(file)
    }

    fun openElsewhere(file: FileEntry, choose: Boolean = false) {
        val activity = host ?: return
        dismissOverlays()
        val intent = launcher.viewIntent(activity, file.path, mimeOf(file.name))
        val shown = if (choose) Intent.createChooser(intent, file.name) else intent
        inWindow(file.name, pendingOf(shown), null) { launcher.start(it, shown, externalBounds()) }
    }

    fun share(files: List<FileEntry>) {
        val activity = host ?: return
        val uris = ArrayList(files.filter { !it.isDir }.map { launcher.shareUri(activity, it.path) })
        if (uris.isEmpty()) return
        val intent = Intent(Intent.ACTION_SEND_MULTIPLE)
            .setType(files.map { mimeOf(it.name) }.distinct().singleOrNull() ?: "*/*")
            .putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        start(Intent.createChooser(intent, null), context.getString(R.string.share))
    }

    /** Uri another app may read when a file is dragged out of NEXUS. */
    fun shareUri(path: String) = host?.let { launcher.shareUri(it, path) }

    private fun externalBounds(): Rect {
        val w = workspacePx
        return Rect(w.left + w.width() / 10, w.top + w.height() / 16, w.right - w.width() / 10, w.bottom - w.height() / 6)
    }

    // endregion
    // region Overlays

    fun toggle(p: Panel) {
        menuState.value = null
        panelState.update { if (it == p) null else p }
    }

    fun showMenu(items: List<MenuItem?>, at: Offset) {
        menuState.value = OpenMenu(items, at)
    }

    fun ask(p: Prompt) {
        dismissOverlays()
        promptState.value = p
    }

    fun confirm(title: String, text: String?, action: String, danger: Boolean = false, onConfirm: () -> Unit) =
        ask(Prompt(title, text, actions = listOf(PromptAction(action, primary = !danger, danger = danger) { onConfirm() })))

    fun askName(title: String, initial: String, action: String, preselect: Int = initial.length, onName: (String) -> Unit) =
        ask(Prompt(title, input = initial, preselect = preselect, actions = listOf(PromptAction(action, primary = true) { onName(it) })))

    fun dismissMenu() {
        menuState.value = null
    }

    fun dismissOverlays() {
        menuState.value = null
        panelState.value = null
        promptState.value = null
    }

    fun say(@StringRes text: Int) = say(context.getString(text))

    fun say(text: String) {
        messageState.value = text
        scope.launch {
            delay(4_000)
            messageState.compareAndSet(text, null)
        }
    }

    fun report(e: Exception) = say(errorText(e))

    fun errorText(e: Throwable): String = when ((e as? EngineException)?.kind) {
        EngineError.NOT_FOUND -> context.getString(R.string.error_not_found)
        EngineError.PERMISSION_DENIED -> context.getString(R.string.error_permission)
        EngineError.ALREADY_EXISTS -> context.getString(R.string.error_exists)
        EngineError.NO_SPACE -> context.getString(R.string.error_space)
        EngineError.CORRUPT -> context.getString(R.string.error_corrupt)
        else -> e.message ?: e.javaClass.simpleName
    }

    // endregion
    // region Shortcuts on the desktop and the taskbar

    fun togglePin(key: String) = container.settings.update {
        it.copy(pinned = if (key in it.pinned) it.pinned - key else it.pinned + key)
    }

    fun toggleFavorite(key: String) = container.settings.update {
        it.copy(favorites = if (key in it.favorites) it.favorites - key else it.favorites + key)
    }

    fun addToDesktop(target: String) = container.settings.update { s ->
        if (s.desktop.any { it.target == target }) return@update s
        val taken = s.desktop.map { it.column to it.row }.toSet()
        val free = generateSequence(0) { it + 1 }.map { it / 5 to it % 5 }.first { it !in taken }
        s.copy(desktop = s.desktop + DesktopItem(target, free.first, free.second))
    }

    fun removeFromDesktop(target: String) = container.settings.update { s -> s.copy(desktop = s.desktop.filterNot { it.target == target }) }

    /** Swaps places when the cell is taken. */
    fun placeOnDesktop(target: String, column: Int, row: Int) = container.settings.update { s ->
        val old = s.desktop.find { it.target == target } ?: return@update s
        s.copy(
            desktop = s.desktop.map {
                when {
                    it.target == target -> it.copy(column = column, row = row)
                    it.column == column && it.row == row -> it.copy(column = old.column, row = old.row)
                    else -> it
                }
            },
        )
    }

    // endregion
    // region Keyboard

    fun trackTextInput(token: Any, active: Boolean) {
        if (active) textFields += token else textFields -= token
    }

    /**
     * Runs before Compose sees the key. Window shortcuts come first, then the focused window. While
     * a text field is active the window gets a key only if it is not one that edits text.
     */
    fun onKey(e: KeyEvent): Boolean {
        if (panelState.value == Panel.SWITCHER && e.action == KeyEvent.ACTION_UP && !e.isAltPressed && !e.isCtrlPressed) {
            panelState.value = null
        }
        if (e.action == KeyEvent.ACTION_DOWN && globalShortcut(e)) return true
        if (promptState.value != null || panelState.value != null || menuState.value != null) return false
        wm.value.focused?.takeIf { it.internal == null }?.let { w ->
            // Back arrives a second time through [back], where a gesture ends as well.
            if (e.keyCode == KeyEvent.KEYCODE_BACK || e.keyCode in keysOfThePhone) return false
            appWindows.send(w.id, e)
            return true
        }
        if (e.action != KeyEvent.ACTION_DOWN) return false
        val typing = textFields.isNotEmpty() && !(e.isCtrlPressed && e.keyCode in keysBesideTyping)
        val id = wm.value.focused?.id ?: return false
        return !typing && keyHandlers[id]?.invoke(e) == true
    }

    private fun globalShortcut(e: KeyEvent): Boolean {
        val focused = wm.value.focused?.id
        val arrow = e.isMetaPressed || (e.isCtrlPressed && e.isAltPressed)
        when (e.keyCode) {
            // Android keeps Alt+Tab for itself on most devices; Ctrl+Tab always arrives.
            KeyEvent.KEYCODE_TAB -> if (e.isAltPressed || e.isCtrlPressed) nextWindow() else return false
            KeyEvent.KEYCODE_ESCAPE -> when {
                e.isCtrlPressed -> toggle(Panel.START)
                promptState.value != null || panelState.value != null || menuState.value != null -> dismissOverlays()
                else -> return false
            }
            KeyEvent.KEYCODE_SPACE -> if (e.isAltPressed) toggle(Panel.START) else return false
            KeyEvent.KEYCODE_META_LEFT, KeyEvent.KEYCODE_META_RIGHT -> return false
            KeyEvent.KEYCODE_F4 -> if (e.isAltPressed && focused != null) close(focused) else return false
            KeyEvent.KEYCODE_F11 -> if (focused != null) toggleFullscreen(focused) else return false
            KeyEvent.KEYCODE_D -> if (arrow) showDesktop() else return false
            KeyEvent.KEYCODE_E -> if (arrow) open(InternalApp.FILES) else return false
            KeyEvent.KEYCODE_DPAD_LEFT -> if (arrow && focused != null) snap(focused, WindowMode.SNAP_START) else return false
            KeyEvent.KEYCODE_DPAD_RIGHT -> if (arrow && focused != null) snap(focused, WindowMode.SNAP_END) else return false
            KeyEvent.KEYCODE_DPAD_UP -> if (arrow && focused != null) snap(focused, WindowMode.MAXIMIZED) else return false
            KeyEvent.KEYCODE_DPAD_DOWN -> if (arrow && focused != null) {
                if (wm.value.focused?.mode == WindowMode.NORMAL) minimize(focused) else snap(focused, WindowMode.NORMAL)
            } else {
                return false
            }
            else -> return false
        }
        return true
    }

    private fun nextWindow() {
        val all = wm.value.windows
        if (all.isEmpty()) return
        menuState.value = null
        panelState.value = Panel.SWITCHER
        // Taking the lowest window each time visits all of them.
        focus(all.first().id)
    }

    // endregion

    companion object {
        private val keysBesideTyping = setOf(KeyEvent.KEYCODE_S, KeyEvent.KEYCODE_F, KeyEvent.KEYCODE_T, KeyEvent.KEYCODE_W, KeyEvent.KEYCODE_N)
        private val keysOfThePhone = setOf(
            KeyEvent.KEYCODE_VOLUME_UP, KeyEvent.KEYCODE_VOLUME_DOWN, KeyEvent.KEYCODE_VOLUME_MUTE, KeyEvent.KEYCODE_POWER,
            KeyEvent.KEYCODE_HOME, KeyEvent.KEYCODE_APP_SWITCH, KeyEvent.KEYCODE_META_LEFT, KeyEvent.KEYCODE_META_RIGHT,
        )

        /** Start of [WindowState.app] while it is not known which app a window shows. */
        const val OTHER = "window:"

        /** Upright like a phone, which every app is made for. */
        private val APP_SIZE = Size(460f, 760f)
        private val APP_WIDE_SIZE = Size(960f, 580f)
        private val APP_MIN_SIZE = Size(280f, 240f)
        private var requests = 0
        private val textNames = setOf("txt", "md", "log", "csv", "nfo", "srt", "conf", "cfg", "env", "gitignore")

        fun isText(f: FileEntry) = f.kind == FileKind.CODE || f.name.substringAfterLast('.', "").lowercase() in textNames

        fun mimeOf(name: String) =
            MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "*/*"
    }
}

/** The NEXUS app in the window, or null for another app. */
val WindowState.internal get() = InternalApp.ofName(app)

/** Key of the app in the window, as used for pinned apps. */
val WindowState.key get() = internal?.key ?: app

/** Label, key and modifiers, for the system's shortcut overview and the settings page. */
val shortcutHelp: List<Triple<Int, Int, Int>> = listOf(
    Triple(R.string.key_start, KeyEvent.KEYCODE_ESCAPE, KeyEvent.META_CTRL_ON),
    Triple(R.string.key_switch, KeyEvent.KEYCODE_TAB, KeyEvent.META_CTRL_ON),
    Triple(R.string.key_close, KeyEvent.KEYCODE_F4, KeyEvent.META_ALT_ON),
    Triple(R.string.key_fullscreen, KeyEvent.KEYCODE_F11, 0),
    Triple(R.string.key_desktop, KeyEvent.KEYCODE_D, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON),
    Triple(R.string.key_files, KeyEvent.KEYCODE_E, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON),
    Triple(R.string.key_snap_left, KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON),
    Triple(R.string.key_snap_right, KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON),
    Triple(R.string.key_search, KeyEvent.KEYCODE_F, KeyEvent.META_CTRL_ON),
)
