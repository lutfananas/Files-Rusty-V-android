package dev.nexus.desktop.host;

import android.app.PendingIntent;
import android.view.InputEvent;
import android.view.Surface;
import dev.nexus.desktop.host.IWindowHostClient;

/**
 * Runs as the adb shell user, which may create displays that accept other apps. Every app window has
 * a display of its own, named by its id.
 */
interface IWindowHost {
    /** APK this host was started from. An older one must not serve an updated app. */
    String apk();
    void attach(IWindowHostClient client);
    /** Creates a display and starts the app on it. */
    int open(in PendingIntent app, in Surface surface, int width, int height, int dpi, boolean keyboardOnPhone);
    void launch(int display, in PendingIntent app);
    /** Without a surface the display is off, and the app on it is paused. */
    void setSurface(int display, in @nullable Surface surface);
    void resize(int display, int width, int height, int dpi);
    /** Closes the app with its display. */
    void close(int display);
    /** Pointer positions are pixels of the surface. */
    oneway void input(int display, in InputEvent event);
}
