package dev.nexus.desktop.desktop

import androidx.annotation.StringRes
import androidx.compose.ui.graphics.vector.ImageVector
import dev.nexus.desktop.R
import dev.nexus.desktop.ui.Icons
import dev.nexus.windowing.Size

/** Apps that live inside NEXUS windows. */
enum class InternalApp(
    @StringRes val label: Int,
    val size: Size,
    val minSize: Size,
    /** Opening it again brings the existing window to the front. */
    val single: Boolean = true,
    /** Listed in the launcher; the others only open files. */
    val listed: Boolean = true,
) {
    FILES(R.string.app_files, Size(980f, 620f), Size(340f, 260f), single = false),
    APPS(R.string.app_apps, Size(860f, 580f), Size(340f, 260f)),
    MONITOR(R.string.app_monitor, Size(780f, 600f), Size(320f, 260f)),
    CONNECT(R.string.app_connect, Size(760f, 600f), Size(320f, 260f)),
    EDITOR(R.string.app_editor, Size(780f, 560f), Size(320f, 220f), single = false),
    SETTINGS(R.string.app_settings, Size(720f, 600f), Size(320f, 260f)),
    VIEWER(R.string.app_viewer, Size(860f, 600f), Size(280f, 220f), single = false, listed = false);

    val key get() = "$PREFIX$name"

    val icon: ImageVector
        get() = when (this) {
            FILES -> Icons.Folder
            APPS -> Icons.SquaresFour
            MONITOR -> Icons.Cpu
            CONNECT -> Icons.Laptop
            EDITOR -> Icons.PencilSimple
            SETTINGS -> Icons.Gear
            VIEWER -> Icons.Image
        }

    companion object {
        private const val PREFIX = "nexus:"

        fun ofKey(key: String) = if (key.startsWith(PREFIX)) entries.find { it.key == key } else null
        fun ofName(name: String) = entries.find { it.name == name }
    }
}
