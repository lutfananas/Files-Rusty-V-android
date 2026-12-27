package dev.nexus.desktop.data

import android.app.ActivityManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.database.ContentObserver
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.media.AudioManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.BatteryManager
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings as AndroidSettings
import dev.nexus.engine.CpuCore
import dev.nexus.engine.Engine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.stateIn
import kotlin.math.roundToInt

data class Battery(val percent: Int = 0, val charging: Boolean = false, val celsius: Float = 0f) {
    companion object {
        fun of(i: Intent) = Battery(
            percent = i.getIntExtra(BatteryManager.EXTRA_LEVEL, 0) * 100 / i.getIntExtra(BatteryManager.EXTRA_SCALE, 100).coerceAtLeast(1),
            charging = i.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) != 0,
            celsius = i.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0) / 10f,
        )
    }
}

enum class NetworkKind { NONE, WIFI, MOBILE, OTHER }

data class Load(
    val ramUsed: Long,
    val ramTotal: Long,
    val cores: List<CpuCore>,
    /** Real load over all cores; known only in root mode. */
    val cpu: Float?,
    val appCpuMs: Long,
    val uptimeMs: Long,
)

/** Device state. Every flow stops listening or polling when nobody watches it. */
class SystemRepository(
    private val context: Context,
    scope: CoroutineScope,
    private val engine: Engine,
    private val root: RootTools,
    private val settings: SettingsStore,
) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val shared = SharingStarted.WhileSubscribed(2_000)
    private val handler = Handler(Looper.getMainLooper())

    val battery: StateFlow<Battery> = callbackFlow {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                trySend(Battery.of(i))
            }
        }
        context.registerReceiver(receiver, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        awaitClose { context.unregisterReceiver(receiver) }
    }.stateIn(scope, shared, context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))?.let(Battery::of) ?: Battery())

    val network: StateFlow<NetworkKind> = callbackFlow {
        val manager = context.getSystemService(ConnectivityManager::class.java)
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(n: Network, c: NetworkCapabilities) {
                trySend(
                    when {
                        c.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> NetworkKind.WIFI
                        c.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> NetworkKind.MOBILE
                        else -> NetworkKind.OTHER
                    },
                )
            }

            override fun onLost(n: Network) {
                trySend(NetworkKind.NONE)
            }
        }
        manager.registerDefaultNetworkCallback(callback)
        awaitClose { manager.unregisterNetworkCallback(callback) }
    }.stateIn(scope, shared, NetworkKind.NONE)

    /** Media volume, 0..1. */
    val volume: StateFlow<Float> = observe(AndroidSettings.System.CONTENT_URI) {
        audio.getStreamVolume(AudioManager.STREAM_MUSIC).toFloat() / audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC).coerceAtLeast(1)
    }.stateIn(scope, shared, 0f)

    val brightness: StateFlow<Float> =
        observe(AndroidSettings.System.getUriFor(AndroidSettings.System.SCREEN_BRIGHTNESS)) {
            AndroidSettings.System.getInt(context.contentResolver, AndroidSettings.System.SCREEN_BRIGHTNESS, 128) / 255f
        }.stateIn(scope, shared, 0.5f)

    val bluetooth: StateFlow<Boolean> = observe(AndroidSettings.Global.getUriFor(AndroidSettings.Global.BLUETOOTH_ON)) {
        AndroidSettings.Global.getInt(context.contentResolver, AndroidSettings.Global.BLUETOOTH_ON, 0) != 0
    }.stateIn(scope, shared, false)

    val torch: StateFlow<Boolean> = callbackFlow {
        val cameras = context.getSystemService(CameraManager::class.java)
        val callback = object : CameraManager.TorchCallback() {
            override fun onTorchModeChanged(id: String, enabled: Boolean) {
                if (id == torchCamera) trySend(enabled)
            }
        }
        cameras.registerTorchCallback(callback, handler)
        awaitClose { cameras.unregisterTorchCallback(callback) }
    }.stateIn(scope, shared, false)

    val load: Flow<Load> = flow {
        val memory = ActivityManager.MemoryInfo()
        val activities = context.getSystemService(ActivityManager::class.java)
        var before: CpuTimes? = null
        while (true) {
            activities.getMemoryInfo(memory)
            val native = engine.system()
            val now = if (settings.current.rootMode) root.cpuTimes() else null
            emit(
                Load(
                    ramUsed = memory.totalMem - memory.availMem,
                    ramTotal = memory.totalMem,
                    cores = native.cores,
                    cpu = before?.let { now?.since(it) },
                    appCpuMs = native.processCpuMs,
                    uptimeMs = SystemClock.elapsedRealtime(),
                ),
            )
            before = now
            delay(1_500)
        }
    }

    private val torchCamera: String? by lazy {
        val cameras = context.getSystemService(CameraManager::class.java)
        runCatching {
            cameras.cameraIdList.find { cameras.getCameraCharacteristics(it)[CameraCharacteristics.FLASH_INFO_AVAILABLE] == true }
        }.getOrNull()
    }

    val hasTorch get() = torchCamera != null

    fun setVolume(value: Float) {
        val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        // Fails while a "Do not disturb" rule blocks volume changes.
        runCatching { audio.setStreamVolume(AudioManager.STREAM_MUSIC, (value * max).roundToInt(), 0) }
    }

    val canSetBrightness get() = AndroidSettings.System.canWrite(context)

    fun setBrightness(value: Float) {
        if (!canSetBrightness) return
        val resolver = context.contentResolver
        AndroidSettings.System.putInt(
            resolver,
            AndroidSettings.System.SCREEN_BRIGHTNESS_MODE,
            AndroidSettings.System.SCREEN_BRIGHTNESS_MODE_MANUAL,
        )
        AndroidSettings.System.putInt(resolver, AndroidSettings.System.SCREEN_BRIGHTNESS, (value * 255).roundToInt().coerceIn(1, 255))
    }

    fun setTorch(on: Boolean) {
        val id = torchCamera ?: return
        // Another app may be holding the camera.
        runCatching { context.getSystemService(CameraManager::class.java).setTorchMode(id, on) }
    }

    private fun <T> observe(uri: android.net.Uri, read: () -> T) = callbackFlow {
        val observer = object : ContentObserver(handler) {
            override fun onChange(selfChange: Boolean) {
                trySend(read())
            }
        }
        context.contentResolver.registerContentObserver(uri, true, observer)
        trySend(read())
        awaitClose { context.contentResolver.unregisterContentObserver(observer) }
    }
}
