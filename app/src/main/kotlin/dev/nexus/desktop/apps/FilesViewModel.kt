package dev.nexus.desktop.apps

import android.view.KeyEvent
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.nexus.desktop.Container
import dev.nexus.desktop.R
import dev.nexus.desktop.data.isDocument
import dev.nexus.desktop.desktop.FileClip
import dev.nexus.desktop.desktop.Prompt
import dev.nexus.desktop.desktop.PromptAction
import dev.nexus.engine.Conflict
import dev.nexus.engine.EngineError
import dev.nexus.engine.EngineException
import dev.nexus.engine.FileEntry
import dev.nexus.engine.ListOptions
import dev.nexus.engine.SortKey
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class Tab(
    val id: Int,
    val path: String,
    val back: List<String> = emptyList(),
    val forward: List<String> = emptyList(),
    /** Null while loading for the first time. */
    val entries: List<FileEntry>? = null,
    val error: String? = null,
    val denied: Boolean = false,
    val selection: Set<String> = emptySet(),
    /** Item the keyboard moves from and Shift selects from. */
    val anchor: String? = null,
    val cursor: String? = null,
    val filter: String = "",
) {
    val selected get() = entries.orEmpty().filter { it.path in selection }
}

data class Pane(val tabs: List<Tab>, val activeId: Int) {
    val tab get() = tabs.first { it.id == activeId }
}

data class FilesState(val panes: List<Pane>, val active: Int = 0) {
    val pane get() = panes[active]
    val tab get() = pane.tab
}

@OptIn(FlowPreview::class, ExperimentalCoroutinesApi::class)
class FilesViewModel(private val container: Container, start: String?) : ViewModel() {
    private val files = container.files
    private val desktop = container.desktop
    private var nextTab = 1
    private val mutable = MutableStateFlow(FilesState(listOf(paneAt(start ?: files.home))))
    val state: StateFlow<FilesState> = mutable

    /** Cells per row in the grid, 1 in the list; reported by the screen for the arrow keys. */
    var columns = 1

    init {
        repeat(MAX_PANES) { i -> viewModelScope.launch { follow(i) } }
    }

    private fun paneAt(path: String) = nextTab++.let { Pane(listOf(Tab(it, path)), it) }

    private data class Query(val tab: Int, val path: String, val options: ListOptions)

    /** Keeps the visible tab of one pane up to date with its path, the options and the disk. */
    private suspend fun follow(pane: Int) {
        val tab = mutable.map { s -> s.panes.getOrNull(pane)?.tab?.let { Triple(it.id, it.path, it.filter) } }.distinctUntilChanged()
        val options = container.settings.state.filterNotNull().map { ListOptions(it.sort, it.sortDescending, it.showHidden) }.distinctUntilChanged()
        combine(tab, options, desktop.resumes) { t, o, _ -> t?.let { Query(it.first, it.second, o.copy(filter = it.third)) } }
            .collectLatest { q ->
                if (q == null) return@collectLatest
                merge(files.changes, files.watch(q.path)).debounce(200).onStart { emit(Unit) }.collectLatest { load(q) }
            }
    }

    private suspend fun load(q: Query) {
        try {
            val entries = files.list(q.path, q.options)
            val present = entries.mapTo(HashSet()) { it.path }
            edit(q.tab) { if (it.path != q.path) it else it.copy(entries = entries, error = null, denied = false, selection = it.selection intersect present) }
        } catch (e: EngineException) {
            val denied = e.kind == EngineError.PERMISSION_DENIED && !files.hasFullAccess
            edit(q.tab) { if (it.path != q.path) it else it.copy(entries = emptyList(), error = desktop.errorText(e), denied = denied, selection = emptySet()) }
        }
    }

    private fun edit(tab: Int, change: (Tab) -> Tab) = mutable.update { s ->
        s.copy(panes = s.panes.map { p -> p.copy(tabs = p.tabs.map { if (it.id == tab) change(it) else it }) })
    }

    private fun editActive(change: (Tab) -> Tab) = edit(mutable.value.tab.id, change)

    // region Navigation

    fun activate(pane: Int) = mutable.update { if (pane in it.panes.indices) it.copy(active = pane) else it }

    fun go(path: String) = editActive {
        if (it.path == path) it else it.visit(path).copy(back = (it.back + it.path).takeLast(50), forward = emptyList())
    }

    private fun Tab.visit(p: String) = copy(path = p, entries = null, error = null, selection = emptySet(), anchor = null, cursor = null, filter = "")

    fun back() = editActive { t -> t.back.lastOrNull()?.let { t.visit(it).copy(back = t.back.dropLast(1), forward = t.forward + t.path) } ?: t }

    fun forward() = editActive { t -> t.forward.lastOrNull()?.let { t.visit(it).copy(back = t.back + t.path, forward = t.forward.dropLast(1)) } ?: t }

    fun up() = files.parentOf(mutable.value.tab.path)?.let(::go)

    fun filter(text: String) = editActive { it.copy(filter = text) }

    fun open(e: FileEntry) = if (e.isDir) go(e.path) else desktop.openFile(e)

    fun newTab(path: String = mutable.value.tab.path) = mutable.update { s ->
        val tab = Tab(nextTab++, path)
        s.copy(panes = s.panes.mapIndexed { i, p -> if (i == s.active) Pane(p.tabs + tab, tab.id) else p })
    }

    fun selectTab(pane: Int, id: Int) = mutable.update { s ->
        s.copy(active = pane, panes = s.panes.mapIndexed { i, p -> if (i == pane) p.copy(activeId = id) else p })
    }

    /** The last tab of a split pane takes the pane with it; the very last tab stays. */
    fun closeTab(pane: Int, id: Int) = mutable.update { s ->
        val p = s.panes[pane]
        if (p.tabs.size == 1) return@update if (s.panes.size == 1) s else FilesState(s.panes.filterIndexed { i, _ -> i != pane })
        val at = p.tabs.indexOfFirst { it.id == id }
        val rest = p.tabs.filterNot { it.id == id }
        val next = if (p.activeId == id) rest[at.coerceAtMost(rest.lastIndex)].id else p.activeId
        s.copy(panes = s.panes.mapIndexed { i, q -> if (i == pane) Pane(rest, next) else q })
    }

    fun toggleSplit() = mutable.update { s ->
        if (s.panes.size > 1) FilesState(listOf(s.pane)) else FilesState(s.panes + paneAt(s.tab.path), active = 1)
    }

    // endregion
    // region Selection

    fun select(path: String, toggle: Boolean = false, range: Boolean = false) = editActive { t ->
        val order = t.entries.orEmpty().map { it.path }
        when {
            range && t.anchor in order -> {
                val a = order.indexOf(t.anchor)
                val b = order.indexOf(path)
                t.copy(selection = order.subList(minOf(a, b), maxOf(a, b) + 1).toSet(), cursor = path)
            }
            toggle -> t.copy(selection = if (path in t.selection) t.selection - path else t.selection + path, anchor = path, cursor = path)
            else -> t.copy(selection = setOf(path), anchor = path, cursor = path)
        }
    }

    fun clearSelection() = editActive { it.copy(selection = emptySet()) }

    fun selectAll() = editActive { t -> t.copy(selection = t.entries.orEmpty().mapTo(HashSet()) { it.path }) }

    private fun step(by: Int, range: Boolean): Boolean {
        val t = mutable.value.tab
        val order = t.entries.orEmpty().ifEmpty { return false }
        val at = order.indexOfFirst { it.path == t.cursor }
        select(order[if (at < 0) 0 else (at + by).coerceIn(order.indices)].path, range = range)
        return true
    }

    // endregion
    // region Operations

    fun copyToClip(cut: Boolean, entries: List<FileEntry> = mutable.value.tab.selected) {
        if (entries.isNotEmpty()) desktop.clip.value = FileClip(entries, cut)
    }

    fun paste(dest: String = mutable.value.tab.path) {
        val clip = desktop.clip.value ?: return
        if (clip.cut) desktop.clip.value = null
        transfer(clip.entries, dest, clip.cut)
    }

    /** Dropping moves inside one drive and copies between drives, as desktops do. */
    fun drop(entries: List<FileEntry>, dest: String) {
        if (entries.any { it.path == dest } || entries.all { files.parentOf(it.path) == dest }) return
        transfer(entries, dest, move = files.placeOf(entries.first().path) == files.placeOf(dest))
    }

    private fun transfer(entries: List<FileEntry>, dest: String, move: Boolean) {
        val title = string(if (move) R.string.moving else R.string.copying)
        fun start(c: Conflict) = container.tasks.run(title) { report -> files.transfer(entries, dest, move, c, report) }
        viewModelScope.launch {
            val foreign = entries.filter { files.parentOf(it.path) != dest }.map { it.name.lowercase() }
            val local = !isDocument(dest) && entries.none { isDocument(it.path) }
            val taken = if (!local || foreign.isEmpty()) 0 else {
                runCatching { files.list(dest, ListOptions(showHidden = true)).count { it.name.lowercase() in foreign } }.getOrDefault(0)
            }
            if (taken == 0) return@launch start(Conflict.RENAME)
            desktop.ask(
                Prompt(
                    title = string(R.string.conflict_title, taken),
                    text = string(R.string.conflict_text),
                    actions = listOf(
                        PromptAction(string(R.string.skip)) { start(Conflict.SKIP) },
                        PromptAction(string(R.string.replace)) { start(Conflict.REPLACE) },
                        PromptAction(string(R.string.keep_both), primary = true) { start(Conflict.RENAME) },
                    ),
                ),
            )
        }
    }

    fun delete(entries: List<FileEntry> = mutable.value.tab.selected) {
        if (entries.isEmpty()) return
        val title = if (entries.size == 1) string(R.string.delete_one, entries[0].name) else string(R.string.delete_many, entries.size)
        desktop.confirm(title, string(R.string.delete_text), string(R.string.delete), danger = true) {
            container.tasks.run(string(R.string.deleting)) { report -> files.delete(entries, report) }
        }
    }

    fun rename(e: FileEntry) {
        val stem = if (e.isDir) e.name.length else e.name.lastIndexOf('.').takeIf { it > 0 } ?: e.name.length
        desktop.askName(string(R.string.rename), e.name, string(R.string.rename), stem) { name -> act { files.rename(e.path, name) } }
    }

    fun newFolder(dest: String = mutable.value.tab.path) =
        desktop.askName(string(R.string.new_folder), string(R.string.new_folder), string(R.string.create)) { n -> act { files.createDir(dest, n) } }

    fun newFile(dest: String = mutable.value.tab.path) =
        desktop.askName(string(R.string.new_file), "${string(R.string.untitled)}.txt", string(R.string.create), string(R.string.untitled).length) { n ->
            act { files.createFile(dest, n) }
        }

    fun compress(entries: List<FileEntry>) {
        val dest = mutable.value.tab.path
        val stem = if (entries.size == 1) entries[0].name.substringBeforeLast('.').ifEmpty { entries[0].name } else files.nameOf(dest)
        desktop.askName(string(R.string.compress), "$stem.zip", string(R.string.compress), stem.length) { name ->
            val full = if (name.endsWith(".zip", ignoreCase = true)) name else "$name.zip"
            container.tasks.run(string(R.string.compressing)) { report -> files.zip(entries, dest, full, report) }
        }
    }

    fun extract(e: FileEntry) {
        val dest = mutable.value.tab.path
        container.tasks.run(string(R.string.extracting)) { report -> files.unzip(e.path, dest, report) }
    }

    fun sortBy(key: SortKey) = container.settings.update {
        if (it.sort == key) it.copy(sortDescending = !it.sortDescending)
        // Largest and newest first is what people look for.
        else it.copy(sort = key, sortDescending = key == SortKey.SIZE || key == SortKey.MODIFIED)
    }

    private fun act(block: suspend () -> Unit) {
        viewModelScope.launch {
            try {
                block()
            } catch (e: EngineException) {
                desktop.report(e)
            }
        }
    }

    private fun string(id: Int, vararg args: Any) = container.strings.getString(id, *args)

    // endregion

    fun onKey(e: KeyEvent, focusFilter: () -> Unit): Boolean {
        val t = mutable.value.tab
        val command = e.isCtrlPressed || e.isMetaPressed
        when (e.keyCode) {
            KeyEvent.KEYCODE_COPY -> copyToClip(cut = false)
            KeyEvent.KEYCODE_CUT -> copyToClip(cut = true)
            KeyEvent.KEYCODE_PASTE -> paste()
            KeyEvent.KEYCODE_C -> if (command) copyToClip(cut = false) else return false
            KeyEvent.KEYCODE_X -> if (command) copyToClip(cut = true) else return false
            KeyEvent.KEYCODE_V -> if (command) paste() else return false
            KeyEvent.KEYCODE_A -> if (command) selectAll() else return false
            KeyEvent.KEYCODE_F -> if (command) focusFilter() else return false
            KeyEvent.KEYCODE_T -> if (command) newTab() else return false
            KeyEvent.KEYCODE_W -> if (command) closeTab(mutable.value.active, t.id) else return false
            KeyEvent.KEYCODE_N -> if (command) newFolder() else return false
            KeyEvent.KEYCODE_FORWARD_DEL -> delete()
            // A Mac keyboard has only Backspace, so with Cmd or Ctrl it deletes, as in Finder.
            KeyEvent.KEYCODE_DEL -> if (command) delete() else up()
            KeyEvent.KEYCODE_F2 -> t.selected.singleOrNull()?.let(::rename) ?: return false
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> t.selected.singleOrNull()?.let(::open) ?: return false
            KeyEvent.KEYCODE_ESCAPE -> if (t.selection.isNotEmpty()) clearSelection() else return false
            KeyEvent.KEYCODE_BACK -> if (t.selection.isNotEmpty()) clearSelection() else if (t.back.isNotEmpty()) back() else return false
            KeyEvent.KEYCODE_DPAD_LEFT -> if (e.isAltPressed) back() else return columns > 1 && step(-1, e.isShiftPressed)
            KeyEvent.KEYCODE_DPAD_RIGHT -> if (e.isAltPressed) forward() else return columns > 1 && step(1, e.isShiftPressed)
            KeyEvent.KEYCODE_DPAD_UP -> if (e.isAltPressed) up() else return step(-columns, e.isShiftPressed)
            KeyEvent.KEYCODE_DPAD_DOWN -> return step(columns, e.isShiftPressed)
            else -> return false
        }
        return true
    }

    private companion object {
        const val MAX_PANES = 2
    }
}
