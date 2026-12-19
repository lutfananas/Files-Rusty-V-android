package com.rustyfiles.android.ferry

import com.rustyfiles.android.SHARE_NAME
import android.app.Notification
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.rustyfiles.android.MainActivity
import com.rustyfiles.android.R

/**
 * Keeps the process (and so Ferry) alive while Ferry is on, so another device can send files while the app is in the
 * background, as AirDrop can. Type connectedDevice: it talks to devices on the local network (it holds the Wi-Fi multicast lock).
 */
class FerryService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            com.rustyfiles.android.data.Prefs.update { it.copy(ferryEnabled = false) }
            FerryManager.stop()
            ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
            stopSelf()
            return START_NOT_STICKY
        }
        try {
            ServiceCompat.startForeground(this, 1, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } catch (e: Exception) {
            // not allowed now (started from the background): Ferry still runs while the app is open
            stopSelf()
        }
        return START_NOT_STICKY
    }

    private fun notification(): Notification {
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java).putExtra(MainActivity.EXTRA_TAB, "ferry"),
            PendingIntent.FLAG_IMMUTABLE,
        )
        val stop = PendingIntent.getService(this, 1, Intent(this, FerryService::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE)
        return NotificationCompat.Builder(this, FerryManager.CHANNEL_SERVICE)
            .setSmallIcon(R.drawable.ic_ferry)
            .setContentTitle("$SHARE_NAME is on")
            .setContentText("Nearby rustyfiles devices can send you files")
            .setOngoing(true)
            .setSilent(true)
            .setContentIntent(open)
            .addAction(0, "Turn off", stop)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    companion object {
        private const val ACTION_STOP = "com.rustyfiles.android.ferry.STOP"

        fun start(context: Context) {
            runCatching { ContextCompat.startForegroundService(context, Intent(context, FerryService::class.java)) }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, FerryService::class.java))
        }
    }
}

/** Accept / Decline from an offer's notification. */
class FerryActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getLongExtra(EXTRA_OFFER, -1)
        when (intent.action) {
            ACCEPT -> FerryManager.acceptById(id)
            DECLINE -> FerryManager.rejectById(id)
        }
    }

    companion object {
        const val ACCEPT = "com.rustyfiles.android.ferry.ACCEPT"
        const val DECLINE = "com.rustyfiles.android.ferry.DECLINE"
        const val EXTRA_OFFER = "offer"
    }
}
