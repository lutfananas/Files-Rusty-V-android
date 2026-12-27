package dev.nexus.engine

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.RandomAccessFile

/** Runs against the real Rust library, built for the host. */
class EngineTest {
    @get:Rule val tmp = TemporaryFolder()
    private val engine = Engine()

    @Test fun `names survive the JNI boundary`() = runBlocking {
        val names = listOf("Résumé 📄.txt", "日本語.md", "a\"b'\\.txt")
        // Emoji are the interesting case: JNI strings use modified UTF-8.
        engine.createFile(tmp.root.path, names[0])
        engine.createFile(tmp.root.path, names[1])
        assertEquals(names.take(2).toSet(), engine.list(tmp.root.path).map { it.name }.toSet())
        val e = assertThrows(EngineException::class.java) { runBlocking { engine.createFile(tmp.root.path, names[2]) } }
        assertEquals(EngineError.INVALID_INPUT, e.kind)
    }

    @Test fun `copy, zip, unzip and index work together`() = runBlocking {
        val src = tmp.newFolder("work", "docs")
        src.resolve("nota.txt").writeText("isi")
        val dest = tmp.newFolder("work", "dest").path
        assertEquals(listOf("$dest/docs"), engine.copy(listOf(src.path), dest, Conflict.RENAME))
        val zip = engine.zip(listOf(src.path), dest, "docs.zip")
        val out = engine.unzip(zip, dest)
        assertEquals("isi", engine.readText("$out/docs/nota.txt", 100).text)
        assertEquals(3L, engine.measure(listOf(src.path)).bytesTotal)

        engine.buildIndex(src.path, tmp.root.resolve("idx").path)
        assertEquals("nota.txt", engine.search("nota").single().name)
        assertEquals(1L, engine.storageStats().files)
        assertEquals(1, engine.loadIndex(tmp.root.resolve("idx").path))
        engine.delete(listOf("$dest/docs"))
        assertTrue(engine.list(dest).none { it.name == "docs" })
    }

    @Test fun `cancelling the coroutine stops the native job`() = runBlocking {
        val big = tmp.newFile("big")
        RandomAccessFile(big, "rw").use { it.setLength(16L shl 30) }
        val dest = tmp.newFolder("dest").path
        val started = CompletableDeferred<Unit>()
        val job = launch { engine.copy(listOf(big.path), dest, Conflict.RENAME) { started.complete(Unit) } }
        withTimeout(10_000) {
            started.await()
            job.cancelAndJoin()
        }
        assertEquals(emptyList<FileEntry>(), engine.list(dest, ListOptions(showHidden = true)))
    }

    @Test fun `missing folder is reported by kind`() {
        val e = assertThrows(EngineException::class.java) { runBlocking { engine.list(tmp.root.path + "/gone") } }
        assertEquals(EngineError.NOT_FOUND, e.kind)
    }
}
