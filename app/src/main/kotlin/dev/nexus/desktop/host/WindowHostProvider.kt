package dev.nexus.desktop.host

import android.content.ContentProvider
import android.content.ContentValues
import android.net.Uri
import android.os.Binder
import android.os.Bundle
import android.os.IBinder
import android.os.Process
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** The door through which the window host, a process of the adb shell, reaches NEXUS. It holds no data. */
class WindowHostProvider : ContentProvider() {
    override fun onCreate() = true

    override fun call(method: String, arg: String?, extras: Bundle?): Bundle? {
        val uid = Binder.getCallingUid()
        if (uid != Process.SHELL_UID && uid != Process.ROOT_UID) throw SecurityException("Only the window host may call this")
        if (method != ATTACH) return null
        val offered = IWindowHost.Stub.asInterface(extras?.getBinder(HOST)) ?: return null
        return Bundle().apply { putBoolean(ACCEPTED, accept(offered, context!!.applicationInfo.sourceDir)) }
    }

    override fun query(uri: Uri, projection: Array<String>?, selection: String?, args: Array<String>?, order: String?) = null
    override fun getType(uri: Uri): String? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, args: Array<String>?) = 0
    override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<String>?) = 0

    companion object {
        const val AUTHORITY = "dev.nexus.desktop.windows"
        const val ATTACH = "attach"
        const val HOST = "host"
        const val ACCEPTED = "accepted"

        private val current = MutableStateFlow<IWindowHost?>(null)

        /** The host, or null when none was started. */
        val host: StateFlow<IWindowHost?> = current

        @Synchronized
        fun accept(offered: IWindowHost, apk: String): Boolean {
            if (current.value?.asBinder()?.isBinderAlive == true || offered.apk() != apk) return false
            offered.asBinder().linkToDeath(IBinder.DeathRecipient { current.compareAndSet(offered, null) }, 0)
            current.value = offered
            return true
        }
    }
}
