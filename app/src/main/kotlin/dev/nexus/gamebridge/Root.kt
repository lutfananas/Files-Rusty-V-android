package dev.nexus.gamebridge

import android.content.Context
import java.io.File
import java.io.IOException
import java.util.concurrent.TimeUnit

/** What the app does as root: assets/probe.sh reads the phone once, and the Rust program records a game. */
class Root(private val context: Context) {
    val log = File(context.filesDir, "record.log")
    private val running = File(context.filesDir, "record.log.run")

    /** Null when root is missing or was refused. */
    fun probe(onSection: (String) -> Unit): String? {
        val process = su("sh ${script("probe.sh")}") ?: return null
        val out = StringBuilder()
        process.inputStream.bufferedReader().forEachLine {
            if (it.startsWith("## ")) onSection(it.drop(3))
            out.appendLine(it)
        }
        process.waitFor()
        // A refused request can still print a message, so look for the end of the script instead.
        return if ("## Selesai" in out) redact(out.toString()) else null
    }

    fun available(): Boolean {
        val process = su("id -u") ?: return false
        val id = process.inputStream.bufferedReader().readText().trim().lines().last()
        return process.waitFor() == 0 && id == "0"
    }

    /** Detached from the app, because the system may stop the app while the game is in front. */
    fun startRecording(game: String, seconds: Int): Boolean {
        require(PACKAGE.matches(game))
        log.writeText("")
        running.writeText("1")
        // A program that carries the name of a library, because that is how Android installs it.
        val recorder = "${context.applicationInfo.nativeLibraryDir}/libbridge.so"
        val process = su("setsid $recorder record ${log.path} $game $seconds $STEP </dev/null >/dev/null 2>&1 &")
        val ok = process != null && process.waitFor(15, TimeUnit.SECONDS) && process.exitValue() == 0
        if (!ok) stopRecording()
        return ok
    }

    fun stopRecording() { running.delete() }

    val isRecording get() = running.exists() && System.currentTimeMillis() - log.lastModified() < 60_000

    private fun script(name: String) = File(context.filesDir, name).also { file ->
        context.assets.open(name).use { from -> file.outputStream().use(from::copyTo) }
    }.path

    private fun su(command: String): Process? = try {
        ProcessBuilder("su", "-c", command).redirectErrorStream(true).start().also { it.outputStream.close() }
    } catch (e: IOException) {
        null
    }

    private companion object {
        /** Seconds between two samples. */
        const val STEP = 2
        val PACKAGE = Regex("[A-Za-z0-9_.]+")
    }
}
