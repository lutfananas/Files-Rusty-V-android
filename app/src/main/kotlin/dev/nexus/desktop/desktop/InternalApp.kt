package dev.nexus.desktop.desktop

import androidx.annotation.StringRes
import androidx.compose.ui.graphics.Color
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

    /** Of the icon, from top to bottom. */
    val colors: List<Color>
        get() = when (this) {
            FILES -> listOf(Color(0xFF5AC0FF), Color(0xFF1767E8))
            APPS -> listOf(Color(0xFFA78BFF), Color(0xFF5B34DA))
            MONITOR -> listOf(Color(0xFF4FE08F), Color(0xFF0B9A55))
            CONNECT -> listOf(Color(0xFF55E3DC), Color(0xFF0A87A0))
            EDITOR -> listOf(Color(0xFFFFC554), Color(0xFFEF7A12))
            SETTINGS -> listOf(Color(0xFFAFB7C6), Color(0xFF5A6374))
            VIEWER -> listOf(Color(0xFFFF86B1), Color(0xFFDB2F6E))
        }

    val icon: ImageVector
        get() = when (this) {
            FILES -> Icons.FolderFill
            APPS -> Icons.SquaresFourFill
            MONITOR -> Icons.CpuFill
            CONNECT -> Icons.LaptopFill
            EDITOR -> Icons.PencilSimpleFill
            SETTINGS -> Icons.GearSixFill
            VIEWER -> Icons.ImageFill
        }

    companion object {
        private const val PREFIX = "nexus:"

        fun ofKey(key: String) = if (key.startsWith(PREFIX)) entries.find { it.key == key } else null
        fun ofName(name: String) = entries.find { it.name == name }
    }
}
