package com.rustyfiles.android

import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.video.VideoFrameDecoder
import com.rustyfiles.android.data.Prefs
import com.rustyfiles.android.ferry.FerryManager

class RustyApp : Application(), SingletonImageLoader.Factory {
    override fun onCreate() {
        super.onCreate()
        Prefs.init(this)
        FerryManager.init(this)
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(FerryManager.CHANNEL_OFFERS, "$SHARE_NAME offers", NotificationManager.IMPORTANCE_HIGH).apply {
            description = "Another device wants to send you files"
        })
        nm.createNotificationChannel(NotificationChannel(FerryManager.CHANNEL_SERVICE, "$SHARE_NAME receiving", NotificationManager.IMPORTANCE_LOW).apply {
            description = "Shown while $SHARE_NAME can receive files in the background"
        })
    }

    /** Thumbnails: pictures and the first frame of videos, decoded off the main thread. */
    override fun newImageLoader(context: PlatformContext): ImageLoader =
        ImageLoader.Builder(context)
            .components { add(VideoFrameDecoder.Factory()) }
            .build()
}
