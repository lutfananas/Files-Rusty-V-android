package dev.nexus.desktop.data

import dev.nexus.engine.Engine
import dev.nexus.engine.EngineError
import dev.nexus.engine.EngineException
import dev.nexus.engine.Progress
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.io.File

data class FileTask(val id: Int, val title: String, val progress: Progress)

/** Long file operations. They belong to the app, not to a window, so closing a window does not stop them. */
class FileTasks(private val scope: CoroutineScope, private val onError: (Exception) -> Unit) {
    private val state = MutableStateFlow<List<FileTask>>(emptyList())
    private val jobs = mutableMapOf<Int, Job>()
    private var nextId = 0
    val running: StateFlow<List<FileTask>> = state

    fun run(title: String, block: suspend (report: (Progress) -> Unit) -> Unit) {
        val id = nextId++
        state.update { it + FileTask(id, title, Progress()) }
        jobs[id] = scope.launch {
            try {
                block { p -> state.update { all -> all.map { if (it.id == id) it.copy(progress = p) else it } } }
            } catch (e: CancellationException) {
                throw e
            } catch (e: EngineException) {
                if (e.kind != EngineError.CANCELLED) onError(e)
            } catch (e: Exception) {
                onError(e)
            } finally {
                state.update { all -> all.filterNot { it.id == id } }
                jobs -= id
            }
        }
    }

    fun cancel(id: Int) {
        jobs[id]?.cancel()
    }
}

/** Search index over internal storage: loaded from the cache at once, rebuilt only when it is old. */
class FileIndex(
    private val engine: Engine,
    private val scope: CoroutineScope,
    private val root: String,
    private val cache: File,
    private val allowed: () -> Boolean,
) {
    sealed interface State {
        data object Missing : State
        data class Building(val items: Long) : State
        data class Ready(val items: Int) : State
    }

    private val mutable = MutableStateFlow<State>(State.Missing)
    val state: StateFlow<State> = mutable
    private var job: Job? = null

    /** Called when the user searches or opens the storage view; nothing scans in the background. */
    fun prepare(force: Boolean = false) {
        if (!allowed() || job?.isActive == true) return
        val fresh = System.currentTimeMillis() - cache.lastModified() < MAX_AGE_MS
        if (!force && fresh && mutable.value is State.Ready) return
        job = scope.launch {
            try {
                if (mutable.value is State.Missing && cache.exists()) {
                    // A damaged cache is no problem: the scan below replaces it.
                    runCatching { mutable.value = State.Ready(engine.loadIndex(cache.path)) }
                }
                if (!force && fresh && mutable.value is State.Ready) return@launch
                val usable = mutable.value is State.Ready
                val count = engine.buildIndex(root, cache.path) { if (!usable) mutable.value = State.Building(it.filesDone) }
                mutable.value = State.Ready(count)
            } catch (e: EngineException) {
                if (mutable.value !is State.Ready) mutable.value = State.Missing
            }
        }
    }

    private companion object {
        const val MAX_AGE_MS = 30 * 60_000L
    }
}
