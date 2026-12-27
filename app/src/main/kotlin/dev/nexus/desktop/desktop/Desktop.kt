package dev.nexus.desktop.desktop

import android.app.Activity
import android.app.PendingIntent
import android.app.role.RoleManager
import android.content.Context
import android.content.Intent
import android.graphics.Rect
import android.view.KeyEvent
import android.webkit.MimeTypeMap
import androidx.annotation.StringRes
import androidx.compose.ui.geometry.Offset
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.ViewModelStoreOwner
import dev.nexus.desktop.Container
import dev.nexus.desktop.R
import dev.nexus.desktop.data.DesktopItem
import dev.nexus.desktop.data.SessionStore
import dev.nexus.desktop.data.isDocument
import dev.nexus.desktop.ui.MenuItem
import dev.nexus.engine.EngineError
import dev.nexus.engine.EngineException
import dev.nexus.engine.FileEntry
import dev.nexus.engine.FileKind
import dev.nexus.windowing.WindowManager
import dev.nexus.windowing.WindowMode
import dev.nexus.windowing.WindowSpec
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
    private val launcher = AppLauncher(container.settings, container.root)
    private val wm = MutableStateFlow(WindowManager())
    private val panelState = MutableStateFlow<Panel?>(null)
    private val menuState = MutableStateFlow<OpenMenu?>(null)
    private val promptState = MutableStateFlow<Prompt?>(null)
    private val messageState = MutableStateFlow<String?>(null)
    private val externalState = MutableStateFlow<List<String>>(emptyList())
    private val displayState = MutableStateFlow(0)
    private val stores = mutableMapOf<Int, ViewModelStore>()
    private val keyHandlers = mutableMapOf<Int, (KeyEvent) -> Boolean>()
    private val closeGuards = mutableMapOf<Int, () -> Boolean>()
    private val textFields = mutableSetOf<Any>()
    private var host: Activity? = null

    /** Screen area for windows of other apps, in pixels of the current display. */
    var workspacePx = Rect()

    val windows: StateFlow<WindowManager> = wm
    val panel: StateFlow<Panel?> = panelState
    val menu: StateFlow<OpenMenu?> = menuState
    val prompt: StateFlow<Prompt?> = promptState
    val message: StateFlow<String?> = messageState

    /** Other apps started from here, latest last. Android does not tell apps when they are closed. */
    val external: StateFlow<List<String>> = externalState

    /** Id of the display that shows the desktop. */
    val display: StateFlow<Int> = displayState
    val clip = MutableStateFlow<FileClip?>(null)

    /** Bumped whenever the desktop returns to the front, to re-read permissions granted elsewhere. */
    val resumes = MutableStateFlow(0)

    init {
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
        remember(app.key)
    }

    fun focus(id: Int) = wm.update { it.focus(id) }

    fun close(id: Int) {
        if (closeGuards[id]?.invoke() != false) forceClose(id)
    }

    fun forceClose(id: Int) {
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
        val app = InternalApp.ofKey(key)
        if (app == null) {
            launch(key)
            return
        }
        val mine = wm.value.windows.filter { it.app == app.name }
        val focused = wm.value.focused
        dismissOverlays()
        when {
            mine.isEmpty() -> open(app)
            // A second click minimises, and a group is cycled through.
            focused?.app == app.name && mine.size == 1 -> minimize(focused.id)
            else -> focus((mine.firstOrNull { !it.minimized && it.id != focused?.id } ?: mine.first()).id)
        }
    }

    fun launch(key: String, split: Boolean = false) {
        InternalApp.ofKey(key)?.let { return open(it) }
        val app = container.apps.find(key) ?: return say(R.string.app_missing)
        val activity = host ?: return
        dismissOverlays()
        scope.launch {
            if (launcher.launch(activity, app, externalBounds(), split)) {
                externalState.update { it - key + key }
                remember(key)
            } else {
                say(R.string.launch_failed)
            }
        }
    }

    fun forgetExternal(key: String) = externalState.update { it - key }

    fun start(intent: Intent) {
        val activity = host ?: return
        dismissOverlays()
        if (!launcher.start(activity, intent)) say(R.string.launch_failed)
    }

    fun send(pending: PendingIntent) {
        val activity = host ?: return
        dismissOverlays()
        if (!launcher.send(activity, pending)) say(R.string.launch_failed)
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
        if (!launcher.start(activity, shown, externalBounds())) say(R.string.no_app_for_file)
    }

    fun share(files: List<FileEntry>) {
        val activity = host ?: return
        val uris = ArrayList(files.filter { !it.isDir }.map { launcher.shareUri(activity, it.path) })
        if (uris.isEmpty()) return
        val intent = Intent(Intent.ACTION_SEND_MULTIPLE)
            .setType(files.map { mimeOf(it.name) }.distinct().singleOrNull() ?: "*/*")
            .putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        start(Intent.createChooser(intent, null))
    }

    /** Uri another app may read when a file is dragged out of NEXUS. */
    fun shareUri(path: String) = host?.let { launcher.shareUri(it, path) }

    private fun externalBounds(): Rect {
        val w = workspacePx
        val step = w.height() / 24 * (externalState.value.size % 4)
        return Rect(w.left + w.width() / 10 + step, w.top + w.height() / 16 + step, w.right - w.width() / 10 + step, w.bottom - w.height() / 6 + step)
    }

    private fun remember(key: String) = container.settings.update { it.copy(recents = (listOf(key) + (it.recents - key)).take(12)) }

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
        if (e.action != KeyEvent.ACTION_DOWN) return false
        if (globalShortcut(e)) return true
        if (promptState.value != null || panelState.value != null || menuState.value != null) return false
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
        private val textNames = setOf("txt", "md", "log", "csv", "nfo", "srt", "conf", "cfg", "env", "gitignore")

        fun isText(f: FileEntry) = f.kind == FileKind.CODE || f.name.substringAfterLast('.', "").lowercase() in textNames

        fun mimeOf(name: String) =
            MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "*/*"
    }
}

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
