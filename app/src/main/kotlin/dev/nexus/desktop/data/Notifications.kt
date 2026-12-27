package dev.nexus.desktop.data

import android.app.Notification
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.provider.Settings as AndroidSettings
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

data class NotificationEntry(
    val key: String,
    val packageName: String,
    val title: String,
    val text: String,
    val postedMs: Long,
    val clearable: Boolean,
    val intent: PendingIntent?,
)

/** Mirrors the system notifications once the user allows it. Nothing is stored or sent anywhere. */
class NotificationListener : NotificationListenerService() {
    override fun onListenerConnected() {
        instance = this
        link.value = true
        publish()
    }

    override fun onListenerDisconnected() {
        instance = null
        link.value = false
        entries.value = emptyList()
    }

    override fun onNotificationPosted(sbn: StatusBarNotification) = publish()

    override fun onNotificationRemoved(sbn: StatusBarNotification) = publish()

    private fun publish() {
        // The system may disconnect the listener between the event and this call.
        val active = runCatching { activeNotifications }.getOrNull() ?: return
        entries.value = active
            .filter { it.notification.flags and Notification.FLAG_GROUP_SUMMARY == 0 }
            .mapNotNull { it.toEntry() }
            .sortedByDescending { it.postedMs }
    }

    private fun StatusBarNotification.toEntry(): NotificationEntry? {
        val extras = notification.extras
        val title = extras.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty()
        val text = extras.getCharSequence(Notification.EXTRA_TEXT)?.toString().orEmpty()
        if (title.isBlank() && text.isBlank()) return null
        return NotificationEntry(key, packageName, title, text, postTime, isClearable, notification.contentIntent)
    }

    companion object {
        private var instance: NotificationListener? = null
        private val entries = MutableStateFlow<List<NotificationEntry>>(emptyList())
        val active: StateFlow<List<NotificationEntry>> = entries
        private val link = MutableStateFlow(false)
        val connected: StateFlow<Boolean> = link

        fun dismiss(key: String) {
            instance?.cancelNotification(key)
        }

        fun dismissAll() {
            instance?.cancelAllNotifications()
        }

        fun allowed(context: Context): Boolean =
            AndroidSettings.Secure.getString(context.contentResolver, "enabled_notification_listeners").orEmpty()
                .split(':').any { ComponentName.unflattenFromString(it)?.packageName == context.packageName }
    }
}
