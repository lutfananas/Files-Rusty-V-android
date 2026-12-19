package com.rustyfiles.android.core

/**
 * Ferry, rustyfiles' AirDrop-like sending (crate rf-nearby): the same protocol as the Windows, macOS and Linux apps.
 * Events arrive on rf-nearby's own threads through [FerryListener.onEvent].
 */
object FerryCore {
    init {
        System.loadLibrary("rf_android")
    }

    external fun start(
        name: String,
        stateDir: String,
        inbox: String,
        autoAcceptTrusted: Boolean,
        everyoneMinutes: Int,
        listener: FerryListener,
    ): Boolean

    external fun stop()
    external fun isRunning(): Boolean

    /** JSON: {id,fingerprint,port,visibility} */
    external fun info(): String

    /** 0 off, 1 trusted devices only, 2 everyone */
    external fun setVisibility(visibility: Int)
    external fun refresh()
    external fun peers(): String
    external fun trusted(): String
    external fun send(peerId: String, paths: Array<String>): Long
    external fun sendToAddress(address: String, paths: Array<String>): Long
    external fun accept(offerId: Long, destDir: String)
    external fun reject(offerId: Long)
    external fun pair(peerId: String)
    external fun pairWithAddress(address: String, peerId: String?)
    external fun confirmPairing(peerId: String, ok: Boolean)
    external fun forget(peerId: String)
    external fun cancel(transfer: Long)

    /** kind: 0 unknown, 1 wifi, 2 ethernet, 3 other */
    external fun setLink(kind: Int, mbps: Int)
    external fun measureSpeed(peerId: String): Long
}

fun interface FerryListener {
    fun onEvent(kind: String, json: String)
}
