package dev.nexus.desktop.host

import android.annotation.SuppressLint
import android.app.ActivityManager
import android.app.Application
import android.app.Instrumentation
import android.content.AttributionSource
import android.content.Context
import android.content.ContextWrapper
import android.content.pm.ApplicationInfo
import android.graphics.Point
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.hardware.display.VirtualDisplayConfig
import android.hardware.input.InputManager
import android.os.Binder
import android.os.Build
import android.os.Bundle
import android.os.IBinder
import android.os.IInterface
import android.os.Process
import android.view.InputEvent
import android.view.MotionEvent
import android.view.Surface
import androidx.annotation.RequiresApi
import java.lang.reflect.InvocationTargetException

/*
 * System calls that have no public counterpart. They run only in the window host, never in the app.
 * Which calls a shell process can make, and in which order, follows the server part of scrcpy
 * (https://github.com/Genymobile/scrcpy, Apache License 2.0).
 */

private const val SHELL = "com.android.shell"

/** A process started by `app_process` has no application context, so one is put together here. */
@SuppressLint("PrivateApi", "DiscouragedPrivateApi", "BlockedPrivateApi", "SoonBlockedPrivateApi")
fun shellContext(): Context {
    val threadClass = Class.forName("android.app.ActivityThread")
    val thread = threadClass.getDeclaredConstructor().apply { isAccessible = true }.newInstance()
    threadClass.set("sCurrentActivityThread", null, thread)
    threadClass.set("mSystemThread", thread, true)
    // Some systems read the configuration of the process while creating a display.
    optional {
        val controller = Class.forName("android.app.ConfigurationController")
            .getDeclaredConstructor(Class.forName("android.app.ActivityThreadInternal"))
            .apply { isAccessible = true }.newInstance(thread)
        threadClass.set("mConfigurationController", thread, controller)
    }
    optional {
        val data = Class.forName("android.app.ActivityThread\$AppBindData")
        val bound = data.getDeclaredConstructor().apply { isAccessible = true }.newInstance()
        data.set("appInfo", bound, ApplicationInfo().apply { packageName = SHELL })
        threadClass.set("mBoundApplication", thread, bound)
    }
    val context = ShellContext(threadClass.getDeclaredMethod("getSystemContext").invoke(thread) as Context)
    optional { threadClass.set("mInitialApplication", thread, Instrumentation.newApplication(Application::class.java, context)) }
    return context
}

private fun Class<*>.set(field: String, target: Any?, value: Any?) = getDeclaredField(field).apply { isAccessible = true }.set(target, value)

/** For preparations that only some systems need or have. */
private inline fun optional(block: () -> Unit) {
    try {
        block()
    } catch (_: ReflectiveOperationException) {
    }
}

private class ShellContext(base: Context) : ContextWrapper(base) {
    override fun getPackageName() = SHELL
    override fun getOpPackageName() = SHELL
    override fun getApplicationContext() = this
    override fun getDeviceId() = 0
    @RequiresApi(Build.VERSION_CODES.S)
    override fun getAttributionSource() = AttributionSource.Builder(Process.SHELL_UID).setPackageName(SHELL).build()
}

@SuppressLint("PrivateApi", "DiscouragedPrivateApi", "BlockedPrivateApi", "SoonBlockedPrivateApi")
class ShellSystem(private val context: Context) {
    private val displays = DisplayManager::class.java.getDeclaredConstructor(Context::class.java)
        .apply { isAccessible = true }.newInstance(context)
    private val input = context.getSystemService(InputManager::class.java)
    private val inject = InputManager::class.java.getMethod("injectInputEvent", InputEvent::class.java, Int::class.javaPrimitiveType)
    private val setDisplay = InputEvent::class.java.getMethod("setDisplayId", Int::class.javaPrimitiveType)
    private val setActionButton = MotionEvent::class.java.getMethod("setActionButton", Int::class.javaPrimitiveType)
    private val activities = service(Context.ACTIVITY_SERVICE, "android.app.IActivityManager")
    private val windows = service(Context.WINDOW_SERVICE, "android.view.IWindowManager")

    // Most of these flags are hidden from the SDK.
    @SuppressLint("WrongConstant")
    fun createDisplay(name: String, width: Int, height: Int, dpi: Int, surface: Surface): VirtualDisplay {
        // PUBLIC, PRESENTATION, OWN_CONTENT_ONLY, SUPPORTS_TOUCH, DESTROY_CONTENT_ON_REMOVAL.
        // Without ROTATES_WITH_CONTENT an upright app in a wide window is shown upright, with bars.
        var flags = (1 shl 0) or (1 shl 1) or (1 shl 3) or (1 shl 6) or (1 shl 8)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            // TRUSTED, OWN_DISPLAY_GROUP, ALWAYS_UNLOCKED, TOUCH_FEEDBACK_DISABLED
            flags = flags or (1 shl 10) or (1 shl 11) or (1 shl 12) or (1 shl 13)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            // OWN_FOCUS, DEVICE_DISPLAY_GROUP, STEAL_TOP_FOCUS_DISABLED. NEXUS has to keep the keyboard,
            // or its shortcuts would stop working as soon as an app is clicked.
            flags = flags or (1 shl 14) or (1 shl 15) or (1 shl 16)
            val config = VirtualDisplayConfig.Builder(name, width, height, dpi).setFlags(flags).setSurface(surface)
            // Many phone apps insist on being upright or refuse other sizes, and would leave most of a
            // wide window black. Newer systems let a display overrule that for the apps on it.
            optional {
                config.javaClass.getMethod("setIgnoreActivitySizeRestrictions", Boolean::class.javaPrimitiveType).invoke(config, true)
            }
            return checkNotNull(displays.createVirtualDisplay(config.build())) { "No display" }
        }
        return checkNotNull(displays.createVirtualDisplay(name, width, height, dpi, surface, flags)) { "No display" }
    }

    /** Size as the app sees it, which swaps while an upright app is shown on a wide display. */
    fun logicalSize(display: VirtualDisplay) = Point().also {
        @Suppress("DEPRECATION")
        display.display.getRealSize(it)
    }

    fun inject(event: InputEvent, display: Int) {
        setDisplay(event, display)
        inject(input, event, 0)
    }

    fun setActionButton(event: MotionEvent, button: Int) {
        setActionButton.invoke(event, button)
    }

    /** Where the on-screen keyboard appears for text fields on [display]: on the phone or nowhere. */
    fun setKeyboard(display: Int, onPhone: Boolean) = optional {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            windows.call("setDisplayImePolicy", display, if (onPhone) 1 else 2)
        }
    }

    /** Package in front of every display that has at least one app. */
    fun frontApps(): Map<Int, String> {
        @Suppress("DEPRECATION")
        val tasks = context.getSystemService(ActivityManager::class.java).getRunningTasks(200)
        val field = Class.forName("android.app.TaskInfo").getField("displayId")
        // The list starts with the task used last.
        return tasks.reversed().mapNotNull { t -> (t.topActivity ?: t.baseActivity)?.let { field.getInt(t) to it.packageName } }.toMap()
    }

    fun isRunning(uid: Int): Boolean =
        context.getSystemService(ActivityManager::class.java).runningAppProcesses.orEmpty().any { it.uid == uid }

    /** Calls a content provider without being an installed app. */
    fun callProvider(authority: String, method: String, extras: Bundle): Bundle? {
        val token = Binder()
        val holder = activities.call("getContentProviderExternal", authority, 0, token, null) ?: return null
        try {
            val provider = holder.javaClass.getField("provider").get(holder) ?: return null
            val call = provider.javaClass.methods.filter { it.name == "call" }.maxBy { it.parameterCount }
            val args = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                arrayOf(context.attributionSource, authority, method, null, extras)
            } else {
                arrayOf(SHELL, null, authority, method, null, extras)
            }
            return call.unwrap(provider, args) as Bundle?
        } finally {
            activities.call("removeContentProviderExternalAsUser", authority, token, 0)
        }
    }

    private fun service(name: String, type: String): IInterface {
        val binder = Class.forName("android.os.ServiceManager").getMethod("getService", String::class.java).invoke(null, name) as IBinder
        return Class.forName("$type\$Stub").getMethod("asInterface", IBinder::class.java).invoke(null, binder) as IInterface
    }

    private fun IInterface.call(name: String, vararg args: Any?): Any? {
        val method = javaClass.methods.find { it.name == name && it.parameterCount == args.size } ?: throw NoSuchMethodException(name)
        return method.unwrap(this, args)
    }

    private fun java.lang.reflect.Method.unwrap(target: Any, args: Array<out Any?>): Any? = try {
        isAccessible = true
        invoke(target, *args)
    } catch (e: InvocationTargetException) {
        throw e.targetException
    }
}
