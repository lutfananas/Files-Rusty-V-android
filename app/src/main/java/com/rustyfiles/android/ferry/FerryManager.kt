package com.rustyfiles.android.ferry

import android.Manifest
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.provider.OpenableColumns
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import com.rustyfiles.android.MainActivity
import com.rustyfiles.android.R
import com.rustyfiles.android.core.FerryCore
import com.rustyfiles.android.core.FerryListener
import com.rustyfiles.android.data.Notice
import com.rustyfiles.android.data.Operations
import com.rustyfiles.android.data.Prefs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

data class Peer(
    val id: String,
    val name: String,
    val os: String,
    val trusted: Boolean,
    val link: String,
    val estimateBps: Long,
    val estimateSource: String,
    val rttMs: Int,
)

data class Offer(
    val id: Long,
    val transfer: Long,
    val fromId: String,
    val fromName: String,
    val fromOs: String,
    val trusted: Boolean,
    val names: List<String>,
    val fileCount: Long,
    val totalBytes: Long,
)

data class Transfer(
    val id: Long,
    val outgoing: Boolean,
    val peerName: String,
    val title: String,
    val done: Long = 0,
    val total: Long = 0,
    val finished: Boolean = false,
    val ok: Boolean = false,
    val cancelled: Boolean = false,
    val error: String? = null,
    val paths: List<String> = emptyList(),
    val startedAt: Long = System.currentTimeMillis(),
) {
    val fraction: Float get() = if (total > 0) (done.toFloat() / total).coerceIn(0f, 1f) else 0f
}

data class Pairing(val peerId: String, val peerName: String, val code: String)

data class SpeedTest(val peerId: String, val running: Boolean, val upBps: Long = 0, val downBps: Long = 0, val rttMs: Int = 0, val error: String? = null)

data class FerryState(
    val running: Boolean = false,
    val ready: Boolean = false,
    val problem: String? = null,
    val myId: String = "",
    val fingerprint: String = "",
    val port: Int = 0,
    /** This phone's Wi-Fi address, for "Send to Address" from another device. */
    val address: String? = null,
    val visibility: Int = 1,
    val peers: List<Peer> = emptyList(),
    val trusted: List<Peer> = emptyList(),
    val offers: List<Offer> = emptyList(),
    val transfers: List<Transfer> = emptyList(),
    val pairing: Pairing? = null,
    val speeds: Map<String, SpeedTest> = emptyMap(),
)

/**
 * Ferry for the whole app: one rf-nearby instance, its events as one [state] the screens draw from.
 * Started with the app (when Ferry is on in Settings) and kept alive by [FerryService] so files can arrive in the background.
 */
object FerryManager : FerryListener {
    const val LOCAL_NETWORK_PERMISSION = "android.permission.ACCESS_LOCAL_NETWORK"
    const val CHANNEL_OFFERS = "ferry_offers"
    const val CHANNEL_SERVICE = "ferry_service"

    private lateinit var app: Context
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val _state = MutableStateFlow(FerryState())
    val state: StateFlow<FerryState> = _state
    private var multicast: WifiManager.MulticastLock? = null
    /** Started while Android 17 still blocked the local network: mDNS and QUIC sockets made then stay deaf, so start again once allowed. */
    @Volatile private var startedWithoutLan = false
    private val starting = java.util.concurrent.atomic.AtomicBoolean(false)
    /** Ferry screens on screen, and the visibility to put back when the last one goes (see [screenShowing]). */
    private var screens = 0
    @Volatile private var restoreVisibility: Int? = null

    /** For screenshot tests: draw the screens with a given state, no network. */
    @androidx.annotation.VisibleForTesting
    internal fun showForTest(s: FerryState) {
        _state.value = s
    }

    fun init(context: Context) {
        app = context.applicationContext
    }

    /** Android 17 asks the user before an app may reach other devices of the local network (mDNS and Ferry's QUIC need it). */
    fun needsLocalNetworkPermission(context: Context): Boolean =
        Build.VERSION.SDK_INT >= 37 &&
            ContextCompat.checkSelfPermission(context, LOCAL_NETWORK_PERMISSION) != PackageManager.PERMISSION_GRANTED

    fun start() {
        if (_state.value.running || FerryCore.isRunning()) {
            _state.update { it.copy(running = true) }
            return
        }
        val s = Prefs.settings.value
        if (!s.ferryEnabled) return
        // asked from several places at once (permission result, resume): one start at a time
        if (!starting.compareAndSet(false, true)) return
        startedWithoutLan = needsLocalNetworkPermission(app)
        // Everyone does not outlive the app, as on the desktop: it starts as paired only
        val vis = if (s.ferryVisibility == 2) 1 else s.ferryVisibility
        if (vis != s.ferryVisibility) Prefs.update { it.copy(ferryVisibility = vis) }
        scope.launch {
            try {
                val wifi = app.getSystemService(WifiManager::class.java)
                multicast = wifi?.createMulticastLock("rustyfiles-ferry")?.apply {
                    setReferenceCounted(false)
                    acquire()
                }
                val stateDir = File(app.filesDir, "ferry").apply { mkdirs() }
                File(s.ferryInbox).mkdirs()
                FerryCore.start(s.ferryName, stateDir.absolutePath, s.ferryInbox, s.ferryAutoAcceptTrusted, 10, this@FerryManager)
                FerryCore.setVisibility(vis)
                reportLink()
                val info = JSONObject(FerryCore.info())
                _state.update {
                    it.copy(
                        running = true,
                        myId = info.getString("id"),
                        fingerprint = info.getString("fingerprint"),
                        port = info.getInt("port"),
                        address = localAddress(),
                        visibility = info.getInt("visibility"),
                        trusted = parsePeers(FerryCore.trusted()),
                    )
                }
                FerryService.start(app)
                becomeVisibleForScreen()
            } catch (e: Exception) {
                _state.update { it.copy(running = false, problem = e.message ?: "Ferry could not start") }
            } finally {
                starting.set(false)
            }
        }
    }

    fun stop() {
        scope.launch {
            runCatching { FerryCore.stop() }
            multicast?.let { if (it.isHeld) it.release() }
            multicast = null
            _state.update { FerryState(visibility = it.visibility) }
            FerryService.stop(app)
        }
    }

    /** Name or inbox changed: rf-nearby reads them at start. */
    fun restart() {
        scope.launch {
            runCatching { FerryCore.stop() }
            multicast?.let { if (it.isHeld) it.release() }
            multicast = null
            _state.update { FerryState(visibility = it.visibility) }
            start()
        }
    }

    fun setVisibility(v: Int) {
        restoreVisibility = null
        Prefs.update { it.copy(ferryVisibility = v) }
        _state.update { it.copy(visibility = v) }
        call { FerryCore.setVisibility(v) }
    }

    fun refresh() {
        _state.update { it.copy(address = localAddress()) }
        call { FerryCore.refresh() }
    }

    /** The local network permission may have changed (asked, or allowed in Settings): start, or start again if Ferry ran without it. */
    fun localNetworkChanged() {
        if (!Prefs.settings.value.ferryEnabled) return
        if (_state.value.running && startedWithoutLan && !needsLocalNetworkPermission(app)) restart() else start()
    }

    /**
     * A Ferry screen came on or went off screen. While one is, this phone can be seen by everyone, as a Mac is while its
     * Settings › Ferry page (or Finder's AirDrop window) is open: a Mac or PC that was never paired then lists it and can pair.
     * Leaving puts back "Paired Only" (the ten-minute limit still applies). "Off" is left alone.
     */
    @Synchronized
    fun screenShowing(showing: Boolean) {
        if (showing) {
            if (++screens == 1) becomeVisibleForScreen()
        } else if (screens > 0 && --screens == 0) {
            val previous = restoreVisibility ?: return
            restoreVisibility = null
            if (_state.value.visibility == 2) {
                _state.update { it.copy(visibility = previous) }
                call { FerryCore.setVisibility(previous) }
            }
        }
    }

    @Synchronized
    private fun becomeVisibleForScreen() {
        if (screens == 0 || !_state.value.running || _state.value.visibility != 1) return
        restoreVisibility = 1
        _state.update { it.copy(visibility = 2) }
        call { FerryCore.setVisibility(2) }
    }

    private fun localAddress(): String? {
        val cm = app.getSystemService(ConnectivityManager::class.java) ?: return null
        val lp = cm.getLinkProperties(cm.activeNetwork) ?: return null
        return lp.linkAddresses.map { it.address }.firstOrNull { it is java.net.Inet4Address && !it.isLoopbackAddress }?.hostAddress
    }

    private fun reportLink() {
        val cm = app.getSystemService(ConnectivityManager::class.java) ?: return
        val caps = cm.getNetworkCapabilities(cm.activeNetwork) ?: return
        val kind = when {
            caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> 1
            caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> 2
            else -> 3
        }
        val mbps = (caps.linkDownstreamBandwidthKbps / 1000).coerceAtLeast(0)
        runCatching { FerryCore.setLink(kind, mbps) }
    }

    /** Sends files (paths on disk) to a device on the network. */
    fun send(peer: Peer, paths: List<String>) {
        if (paths.isEmpty()) return
        scope.launch {
            try {
                val tid = FerryCore.send(peer.id, paths.toTypedArray())
                val total = paths.sumOf { com.rustyfiles.android.data.FileRepository.measure(listOf(File(it))).first }
                addTransfer(Transfer(tid, true, peer.name, titleOf(paths.map { File(it).name }), total = total))
            } catch (e: Exception) {
                Operations.notify(Notice(e.message ?: "Could not send", isError = true))
            }
        }
    }

    fun sendToAddress(address: String, paths: List<String>) {
        scope.launch {
            try {
                val tid = FerryCore.sendToAddress(address.trim(), paths.toTypedArray())
                addTransfer(Transfer(tid, true, address, titleOf(paths.map { File(it).name })))
            } catch (e: Exception) {
                Operations.notify(Notice(e.message ?: "Could not send", isError = true))
            }
        }
    }

    /** Files shared from another app (content:// URIs) are copied to the cache first, then sent as files. */
    suspend fun stage(context: Context, uris: List<Uri>): List<String> = withContext(Dispatchers.IO) {
        val dir = File(context.cacheDir, "ferry-out/${System.currentTimeMillis()}").apply { mkdirs() }
        uris.mapNotNull { uri ->
            runCatching {
                if (uri.scheme == "file") return@runCatching uri.path
                var name = "file"
                context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                    if (c.moveToFirst()) name = c.getString(0) ?: name
                }
                val out = com.rustyfiles.android.data.FileRepository.freeName(dir, name.replace('/', '_'))
                context.contentResolver.openInputStream(uri)?.use { input -> out.outputStream().use { input.copyTo(it, 1 shl 20) } }
                out.absolutePath
            }.getOrNull()
        }
    }

    fun accept(offer: Offer) {
        removeOffer(offer.id)
        addTransfer(Transfer(offer.transfer, false, offer.fromName, titleOf(offer.names), total = offer.totalBytes))
        val inbox = Prefs.settings.value.ferryInbox
        call {
            File(inbox).mkdirs()
            FerryCore.accept(offer.id, inbox)
        }
        cancelOfferNotification(offer.id)
    }

    fun reject(offer: Offer) {
        removeOffer(offer.id)
        call { FerryCore.reject(offer.id) }
        cancelOfferNotification(offer.id)
    }

    fun acceptById(id: Long) = _state.value.offers.find { it.id == id }?.let { accept(it) }
    fun rejectById(id: Long) = _state.value.offers.find { it.id == id }?.let { reject(it) }

    fun cancel(t: Transfer) = call { FerryCore.cancel(t.id) }

    fun dismiss(t: Transfer) = _state.update { s -> s.copy(transfers = s.transfers.filterNot { it.id == t.id }) }

    fun pair(peer: Peer) = call { FerryCore.pair(peer.id) }

    fun pairWithAddress(address: String) = call { FerryCore.pairWithAddress(address.trim(), null) }

    fun confirmPairing(ok: Boolean) {
        val p = _state.value.pairing ?: return
        _state.update { it.copy(pairing = null) }
        call { FerryCore.confirmPairing(p.peerId, ok) }
    }

    fun forget(peer: Peer) = call {
        FerryCore.forget(peer.id)
        _state.update { it.copy(trusted = parsePeers(FerryCore.trusted())) }
    }

    fun measureSpeed(peer: Peer) {
        _state.update { it.copy(speeds = it.speeds + (peer.id to SpeedTest(peer.id, true))) }
        call { FerryCore.measureSpeed(peer.id) }
    }

    private fun call(f: () -> Unit) {
        scope.launch {
            try {
                if (FerryCore.isRunning()) f()
            } catch (e: Exception) {
                Operations.notify(Notice(e.message ?: "Ferry error", isError = true))
            }
        }
    }

    private fun titleOf(names: List<String>) = when (names.size) {
        0 -> "Files"
        1 -> names[0]
        else -> "${names[0]} and ${names.size - 1} more"
    }

    private fun addTransfer(t: Transfer) = _state.update { s ->
        val existing = s.transfers.find { it.id == t.id }
        s.copy(transfers = if (existing != null) s.transfers.map { if (it.id == t.id) t.copy(done = it.done, total = maxOf(it.total, t.total)) else it } else listOf(t) + s.transfers)
    }

    private fun removeOffer(id: Long) = _state.update { s -> s.copy(offers = s.offers.filterNot { it.id == id }) }

    private fun parsePeers(json: String): List<Peer> {
        val a = JSONArray(json)
        return (0 until a.length()).map { i ->
            val p = a.getJSONObject(i)
            Peer(
                p.getString("id"), p.getString("name"), p.optString("os"), p.getBoolean("trusted"), p.optString("link"),
                p.optLong("estimateBps"), p.optString("estimateSource"), p.optInt("rttMs"),
            )
        }
    }

    private fun parseOffer(o: JSONObject): Offer {
        val names = o.getJSONArray("names")
        return Offer(
            o.getLong("id"), o.getLong("transfer"), o.getString("fromId"), o.getString("fromName"), o.optString("fromOs"),
            o.getBoolean("trusted"), (0 until names.length()).map { names.getString(it) }, o.getLong("fileCount"), o.getLong("totalBytes"),
        )
    }

    /** rf-nearby's events, on its own threads. */
    override fun onEvent(kind: String, json: String) {
        try {
            val o = if (json.startsWith("[")) null else JSONObject(json)
            when (kind) {
                "peers" -> {
                    val peers = parsePeers(json)
                    _state.update { it.copy(peers = peers) }
                }
                "offer" -> {
                    val offer = parseOffer(o!!)
                    _state.update { it.copy(offers = it.offers.filterNot { x -> x.id == offer.id } + offer) }
                    notifyOffer(offer)
                }
                "receiving" -> {
                    val offer = parseOffer(o!!)
                    addTransfer(Transfer(offer.transfer, false, offer.fromName, titleOf(offer.names), total = offer.totalBytes))
                }
                "progress" -> {
                    val id = o!!.getLong("transfer")
                    val done = o.getLong("done")
                    val total = o.getLong("total")
                    _state.update { s -> s.copy(transfers = s.transfers.map { if (it.id == id) it.copy(done = done, total = total) else it }) }
                }
                "finished" -> {
                    val id = o!!.getLong("transfer")
                    val paths = o.getJSONArray("paths").let { a -> (0 until a.length()).map { a.getString(it) } }
                    val err = if (o.isNull("error")) null else o.getString("error")
                    _state.update { s ->
                        s.copy(transfers = s.transfers.map {
                            if (it.id == id) it.copy(finished = true, ok = o.getBoolean("ok"), cancelled = o.getBoolean("cancelled"), error = err, paths = paths, done = if (o.getBoolean("ok")) it.total else it.done) else it
                        })
                    }
                    val t = _state.value.transfers.find { it.id == id }
                    if (t != null && !t.outgoing && t.ok) {
                        Operations.notify(Notice("Received “${t.title}” from ${t.peerName}", Prefs.settings.value.ferryInbox))
                        paths.firstOrNull()?.let { com.rustyfiles.android.data.MediaScan.scan(app, paths) }
                    } else if (t != null && !t.ok && !t.cancelled) {
                        Operations.notify(Notice(err ?: "Transfer failed", isError = true))
                    }
                }
                "pairingCode" -> {
                    val peer = o!!.getString("peer")
                    val name = (_state.value.peers + _state.value.trusted).find { it.id == peer }?.name ?: peer.take(8)
                    _state.update { it.copy(pairing = Pairing(peer, name, o.getString("code"))) }
                }
                "paired" -> {
                    val ok = o!!.getBoolean("ok")
                    _state.update { it.copy(pairing = null, trusted = runCatching { parsePeers(FerryCore.trusted()) }.getOrDefault(it.trusted)) }
                    Operations.notify(Notice(if (ok) "Paired" else "Pairing was not confirmed", isError = !ok))
                }
                "visibility" -> {
                    val v = o!!.getInt("visibility")
                    restoreVisibility = null
                    Prefs.update { it.copy(ferryVisibility = v) }
                    _state.update { it.copy(visibility = v) }
                }
                "speed" -> {
                    val peer = o!!.getString("peer")
                    val st = SpeedTest(peer, false, o.optLong("upBps"), o.optLong("downBps"), o.optInt("rttMs"), if (o.isNull("error")) null else o.getString("error"))
                    _state.update { it.copy(speeds = it.speeds + (peer to st)) }
                    val name = (_state.value.peers + _state.value.trusted).find { it.id == peer }?.name ?: "the device"
                    Operations.notify(
                        if (st.error != null) Notice("Speed test with $name failed: ${st.error}", isError = true)
                        else Notice("$name: ↑ ${com.rustyfiles.android.data.Format.speed(st.upBps)} ↓ ${com.rustyfiles.android.data.Format.speed(st.downBps)} · ${st.rttMs} ms")
                    )
                }
                "status" -> {
                    val ready = o!!.getBoolean("ready")
                    _state.update { it.copy(ready = ready, problem = if (ready) null else o.optString("reason")) }
                }
            }
        } catch (e: Exception) {
            android.util.Log.w("Ferry", "bad event $kind", e)
        }
    }

    private fun notifyOffer(offer: Offer) {
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(app, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) return
        val open = PendingIntent.getActivity(
            app, offer.id.toInt(),
            Intent(app, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP).putExtra(MainActivity.EXTRA_TAB, "ferry"),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        fun action(accept: Boolean) = PendingIntent.getBroadcast(
            app, (offer.id * 2 + if (accept) 1 else 0).toInt(),
            Intent(app, FerryActionReceiver::class.java).setAction(if (accept) FerryActionReceiver.ACCEPT else FerryActionReceiver.DECLINE)
                .putExtra(FerryActionReceiver.EXTRA_OFFER, offer.id),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val n = NotificationCompat.Builder(app, CHANNEL_OFFERS)
            .setSmallIcon(R.drawable.ic_ferry)
            .setContentTitle("${offer.fromName} wants to send you files")
            .setContentText("${titleOf(offer.names)} · ${com.rustyfiles.android.data.Format.size(offer.totalBytes)}")
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(open)
            .setAutoCancel(true)
            .addAction(0, "Decline", action(false))
            .addAction(0, "Accept", action(true))
            .build()
        app.getSystemService(NotificationManager::class.java).notify(offerNotificationId(offer.id), n)
    }

    private fun offerNotificationId(id: Long) = 10_000 + (id % 100_000).toInt()

    private fun cancelOfferNotification(id: Long) {
        app.getSystemService(NotificationManager::class.java).cancel(offerNotificationId(id))
    }
}
