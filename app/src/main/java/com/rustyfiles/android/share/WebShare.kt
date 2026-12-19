package com.rustyfiles.android.share

import android.app.Notification
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.wifi.WifiManager
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.rustyfiles.android.MainActivity
import com.rustyfiles.android.R
import com.rustyfiles.android.data.MediaScan
import com.rustyfiles.android.data.Prefs
import com.rustyfiles.android.ferry.FerryManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.io.File
import java.io.IOException
import java.net.Inet4Address
import java.net.InetAddress

/** The app's one browser share ([WebShareServer]): its address and what happened, for the sheet and the notification. */
object WebShare {
    data class State(
        val running: Boolean = false,
        val url: String? = null,
        val items: List<File> = emptyList(),
        val downloads: Int = 0,
        val received: List<File> = emptyList(),
        val problem: String? = null,
    )

    private val _state = MutableStateFlow(State())
    val state: StateFlow<State> = _state
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var server: WebShareServer? = null
    private var wifiLock: WifiManager.WifiLock? = null

    /** For screenshot tests: draw the sheet with a given state, no server. */
    @androidx.annotation.VisibleForTesting
    internal fun showForTest(s: State) {
        _state.value = s
    }

    @Synchronized
    fun start(context: Context, paths: List<String>) {
        val app = context.applicationContext
        stopNow(app)
        val ip = wifiAddress(app)
        if (ip == null) {
            _state.value = State(items = paths.map(::File), problem = "Connect this phone to Wi-Fi: the other device opens its Wi-Fi address.")
            return
        }
        val s = Prefs.settings.value
        try {
            val srv = WebShareServer(paths.map(::File), File(s.ferryInbox), ip, s.ferryName, onEvent = { e -> event(app, e) })
            server = srv
            @Suppress("DEPRECATION")
            wifiLock = app.getSystemService(WifiManager::class.java)
                ?.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "rustyfiles-web-share")
                ?.apply { setReferenceCounted(false); acquire() }
            _state.value = State(running = true, url = "http://${ip.hostAddress}:${srv.port}/${srv.key}", items = paths.map(::File))
            WebShareService.start(app)
        } catch (e: IOException) {
            _state.value = State(items = paths.map(::File), problem = "Sharing could not start: ${e.message}")
        }
    }

    @Synchronized
    fun stop(context: Context) = stopNow(context.applicationContext)

    private fun stopNow(app: Context) {
        server?.close()
        server = null
        wifiLock?.let { if (it.isHeld) it.release() }
        wifiLock = null
        if (_state.value.running) WebShareService.stop(app)
        _state.value = State()
    }

    private fun event(app: Context, e: WebShareServer.Event) {
        when (e) {
            is WebShareServer.Event.Downloaded -> _state.update { it.copy(downloads = it.downloads + 1) }
            is WebShareServer.Event.Received -> {
                _state.update { it.copy(received = it.received + e.file) }
                scope.launch { MediaScan.scan(app, listOf(e.file.absolutePath)) }
            }
        }
    }

    /** This phone's IPv4 address on Wi-Fi (or Ethernet): the one a laptop on the same network reaches. Never the mobile data one. */
    fun wifiAddress(context: Context): InetAddress? {
        val cm = context.getSystemService(ConnectivityManager::class.java) ?: return null
        @Suppress("DEPRECATION")
        val networks = listOfNotNull(cm.activeNetwork) + cm.allNetworks.toList()
        for (n in networks.distinct()) {
            val caps = cm.getNetworkCapabilities(n) ?: continue
            if (!caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) && !caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)) continue
            val ip = cm.getLinkProperties(n)?.linkAddresses?.map { it.address }?.firstOrNull { it is Inet4Address && !it.isLoopbackAddress }
            if (ip != null) return ip
        }
        return null
    }
}

/** Keeps the share reachable while the phone sits on the desk with its screen off (no network for background apps in Doze). */
class WebShareService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            WebShare.stop(this)
            stopSelf()
            return START_NOT_STICKY
        }
        try {
            ServiceCompat.startForeground(this, 2, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } catch (e: Exception) {
            stopSelf()
        }
        return START_NOT_STICKY
    }

    private fun notification(): Notification {
        val open = PendingIntent.getActivity(
            this, 2, Intent(this, MainActivity::class.java).putExtra(MainActivity.EXTRA_TAB, "ferry"), PendingIntent.FLAG_IMMUTABLE,
        )
        val stop = PendingIntent.getService(this, 3, Intent(this, WebShareService::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE)
        return NotificationCompat.Builder(this, FerryManager.CHANNEL_SERVICE)
            .setSmallIcon(R.drawable.ic_ferry)
            .setContentTitle("Sharing with a browser")
            .setContentText(WebShare.state.value.url ?: "")
            .setOngoing(true)
            .setSilent(true)
            .setContentIntent(open)
            .addAction(0, "Stop", stop)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    companion object {
        private const val ACTION_STOP = "com.rustyfiles.android.share.STOP"

        fun start(context: Context) {
            runCatching { ContextCompat.startForegroundService(context, Intent(context, WebShareService::class.java)) }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, WebShareService::class.java))
        }
    }
}
