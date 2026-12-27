package dev.nexus.desktop.data

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.runInterruptible
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import java.io.BufferedReader
import java.io.IOException
import java.util.UUID

data class ShellResult(val code: Int, val output: String) {
    val ok get() = code == 0
}

/**
 * One long-lived `su` session, because starting `su` for every command is slow and makes the root
 * manager show a message each time.
 *
 * Commands are assembled only from package names, component names and numbers that Android itself
 * supplied; [quote] is applied to every string.
 */
class RootShell(
    private val command: List<String> = listOf("su"),
    private val io: CoroutineDispatcher = Dispatchers.IO,
) {
    private class Session(val process: Process) {
        val reader: BufferedReader = process.inputStream.bufferedReader()
    }

    private val lock = Mutex()
    private var session: Session? = null

    suspend fun run(script: String, timeoutMs: Long = 8_000): ShellResult = lock.withLock {
        withContext(io) {
            try {
                withTimeout(timeoutMs) { runInterruptible { exchange(script) } }
            } catch (e: TimeoutCancellationException) {
                drop()
                ShellResult(-1, "Timed out")
            } catch (e: IOException) {
                drop()
                ShellResult(-1, e.message.orEmpty())
            } catch (e: Throwable) {
                // The reply was not read, so the next command would receive it.
                drop()
                throw e
            }
        }
    }

    /** Asks for root the first time; false when it is missing or was denied. */
    suspend fun available(): Boolean = run("id -u", timeoutMs = 30_000).let { it.ok && it.output.trim() == "0" }

    suspend fun close() = lock.withLock { drop() }

    private fun exchange(script: String): ShellResult {
        val s = session?.takeIf { it.process.isAlive }
            ?: Session(ProcessBuilder(command).redirectErrorStream(true).start()).also { session = it }
        val mark = "nexus-${UUID.randomUUID()}"
        // A subshell keeps an `exit` or `cd` in the script from affecting the session.
        s.process.outputStream.run {
            write("( $script\n) </dev/null 2>&1; echo \"\n$mark $?\"\n".toByteArray())
            flush()
        }
        val out = StringBuilder()
        while (true) {
            val line = s.reader.readLine() ?: throw IOException("The root shell closed")
            if (line.startsWith(mark)) {
                return ShellResult(line.substringAfter(' ').trim().toIntOrNull() ?: -1, out.toString().trim())
            }
            out.appendLine(line)
        }
    }

    private fun drop() {
        session?.process?.destroy()
        session = null
    }

    companion object {
        fun quote(s: String) = "'" + s.replace("'", "'\\''") + "'"
    }
}
