package dev.nexus.desktop.host

import android.os.Looper
import android.os.Process
import android.system.Os
import android.util.Log

/**
 * Started with `app_process` by `nexus-mac` over adb, or by NEXUS itself in root mode:
 *
 *     CLASSPATH=<apk> app_process / dev.nexus.desktop.host.WindowHostMain
 */
object WindowHostMain {
    @JvmStatic
    fun main(args: Array<String>) {
        if (Process.myUid() == 0) {
            // The system services expect the shell user, and root is not needed for anything here.
            // Binder keeps the user a process had when it first used it, so the program starts over.
            Os.setgid(Process.SHELL_UID)
            Os.setuid(Process.SHELL_UID)
            val name = WindowHostMain::class.java.name
            Os.execve("/system/bin/app_process", arrayOf("app_process", "/", "--nice-name=$PROCESS", name), Os.environ())
        }
        @Suppress("DEPRECATION")
        Looper.prepareMainLooper()
        // An error must end this process instead of leaving windows that no longer react.
        Thread.setDefaultUncaughtExceptionHandler { _, e ->
            Log.e(TAG, "Window host stopped", e)
            Process.killProcess(Process.myPid())
        }
        WindowHost(shellContext()).start()
        Looper.loop()
    }

    const val PROCESS = "nexus-host"
    const val TAG = "NexusHost"
}
