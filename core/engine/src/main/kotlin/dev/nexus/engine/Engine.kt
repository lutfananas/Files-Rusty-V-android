package dev.nexus.engine

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.put
import java.util.concurrent.atomic.AtomicLong

/** Coroutine-friendly face of the Rust engine. Every call leaves the caller's thread. */
class Engine(private val io: CoroutineDispatcher = Dispatchers.IO) {
    private val json = Json { ignoreUnknownKeys = true }
    private val jobIds = AtomicLong(1)

    @Serializable
    private class Failure(val kind: String, val message: String)

    suspend fun list(path: String, options: ListOptions = ListOptions()): List<FileEntry> =
        call("list") { put("path", path); put("options", json.encodeToJsonElement(options)) }

    suspend fun stat(path: String): FileEntry = call("stat") { put("path", path) }

    suspend fun createDir(parent: String, name: String): String =
        call("createDir") { put("parent", parent); put("name", name) }

    suspend fun createFile(parent: String, name: String): String =
        call("createFile") { put("parent", parent); put("name", name) }

    suspend fun rename(path: String, name: String): String = call("rename") { put("path", path); put("name", name) }

    suspend fun copy(sources: List<String>, dest: String, conflict: Conflict, onProgress: (Progress) -> Unit = {}): List<String> =
        job("copy", onProgress) { transfer(sources, dest, conflict) }

    suspend fun move(sources: List<String>, dest: String, conflict: Conflict, onProgress: (Progress) -> Unit = {}): List<String> =
        job("move", onProgress) { transfer(sources, dest, conflict) }

    suspend fun delete(paths: List<String>, onProgress: (Progress) -> Unit = {}) {
        job<JsonElement>("delete", onProgress) { put("paths", json.encodeToJsonElement(paths)) }
    }

    /** Totals of everything below [paths]. */
    suspend fun measure(paths: List<String>): Progress =
        job("measure", {}) { put("paths", json.encodeToJsonElement(paths)) }

    suspend fun zip(sources: List<String>, dest: String, name: String, onProgress: (Progress) -> Unit = {}): String =
        job("zip", onProgress) {
            put("sources", json.encodeToJsonElement(sources))
            put("dest", dest)
            put("name", name)
        }

    suspend fun unzip(archive: String, dest: String, onProgress: (Progress) -> Unit = {}): String =
        job("unzip", onProgress) { put("archive", archive); put("dest", dest) }

    suspend fun sha256(path: String): String = job("sha256", {}) { put("path", path) }

    suspend fun readText(path: String, maxBytes: Int): TextPreview =
        call("readText") { put("path", path); put("max", maxBytes) }

    suspend fun writeText(path: String, text: String) {
        call<JsonElement>("writeText") { put("path", path); put("text", text) }
    }

    /** Returns the number of indexed items. */
    suspend fun buildIndex(root: String, cache: String, onProgress: (Progress) -> Unit = {}): Int =
        job("indexBuild", onProgress) { put("root", root); put("cache", cache) }

    suspend fun loadIndex(cache: String): Int = call("indexLoad") { put("cache", cache) }

    suspend fun search(query: String, kind: FileKind? = null, limit: Int = 50): List<FileEntry> =
        call("indexSearch") { put("query", query); put("kind", kind?.name); put("limit", limit) }

    suspend fun storageStats(largest: Int = 20): StorageStats = call("indexStats") { put("largest", largest) }

    /** Indices into [names], best match first. */
    suspend fun rank(query: String, names: List<String>): List<Int> =
        call("rank") { put("query", query); put("names", json.encodeToJsonElement(names)) }

    suspend fun system(): SystemSnapshot = call("system") {}

    private fun JsonObjectBuilder.transfer(sources: List<String>, dest: String, conflict: Conflict) {
        put("sources", json.encodeToJsonElement(sources))
        put("dest", dest)
        put("conflict", conflict.name)
    }

    /** Runs a cancellable native operation and reports its progress until it ends. */
    private suspend inline fun <reified T> job(
        op: String,
        noinline onProgress: (Progress) -> Unit,
        crossinline args: JsonObjectBuilder.() -> Unit,
    ): T = coroutineScope {
        val id = jobIds.getAndIncrement()
        // The native call cannot be interrupted, only asked to stop, so it is awaited even when cancelled.
        val work = async(io + NonCancellable) { runCatching { invoke(op) { args(); put("job", id) } } }
        val canceller = launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                awaitCancellation()
            } finally {
                withContext(NonCancellable) {
                    // Repeated because the first request may arrive before the job is registered.
                    while (work.isActive) {
                        invoke("cancel") { put("job", id) }
                        delay(20)
                    }
                }
            }
        }
        val poller = launch(io) {
            while (true) {
                delay(100)
                val p = invoke("progress") { put("job", id) }
                if (p != JsonNull) onProgress(json.decodeFromJsonElement(p))
            }
        }
        val result = work.await()
        poller.cancel()
        canceller.cancel()
        json.decodeFromJsonElement(result.getOrThrow())
    }

    private suspend inline fun <reified T> call(op: String, crossinline args: JsonObjectBuilder.() -> Unit): T =
        withContext(io) { json.decodeFromJsonElement(invoke(op) { args() }) }

    private fun invoke(op: String, args: JsonObjectBuilder.() -> Unit): JsonElement {
        val request = buildJsonObject { put("op", op); args() }
        val reply = json.parseToJsonElement(NativeBridge.call(request.toString())) as JsonObject
        reply["error"]?.let {
            val f = json.decodeFromJsonElement<Failure>(it)
            throw EngineException(EngineError.entries.find { e -> e.name == f.kind } ?: EngineError.IO, f.message)
        }
        return reply.getValue("ok")
    }
}
