package dev.nexus.desktop.apps

import android.app.role.RoleManager
import android.content.Intent
import android.net.Uri
import android.provider.Settings as AndroidSettings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.nexus.desktop.BuildConfig
import dev.nexus.desktop.R
import dev.nexus.desktop.data.NotificationListener
import dev.nexus.desktop.data.Orientation
import dev.nexus.desktop.desktop.CUSTOM_WALLPAPER
import dev.nexus.desktop.desktop.LocalContainer
import dev.nexus.desktop.desktop.shortcutHelp
import dev.nexus.desktop.desktop.text
import dev.nexus.desktop.ui.Accent
import dev.nexus.desktop.ui.ControlShape
import dev.nexus.desktop.ui.Glyph
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.NxButton
import dev.nexus.desktop.ui.NxSwitch
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.Section
import dev.nexus.desktop.ui.Segmented
import dev.nexus.desktop.ui.SettingRow
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.WallpaperStyle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException

@Composable
fun SettingsApp() {
    val container = LocalContainer.current
    val store = container.settings
    val settings by store.state.collectAsStateWithLifecycle()
    val s = settings ?: return

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(20.dp)) {
        Section(text(R.string.appearance)) {
            Wallpapers(s.wallpaper)
            SettingRow(text(R.string.accent_color)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Accent.entries.forEach { a ->
                        Box(
                            Modifier
                                .size(30.dp)
                                .clip(CircleShape)
                                .border(2.dp, if (a == s.accent) Palette.text else Color.Transparent, CircleShape)
                                .clickable { store.update { it.copy(accent = a) } }
                                .semantics { contentDescription = a.name.lowercase() }
                                .padding(5.dp)
                                .background(a.color, CircleShape),
                        )
                    }
                }
            }
            SettingRow(text(R.string.interface_size), text(R.string.interface_size_detail)) {
                Segmented(listOf(0f to text(R.string.automatic), 0.75f to "75%", 0.85f to "85%", 1f to "100%", 1.15f to "115%"), s.uiScale) { v -> store.update { it.copy(uiScale = v) } }
            }
            SettingRow(text(R.string.widgets), text(R.string.widgets_detail)) { NxSwitch(s.showWidgets, text(R.string.widgets)) { v -> store.update { it.copy(showWidgets = v) } } }
        }
        Section(text(R.string.behaviour)) {
            SettingRow(text(R.string.windowed_apps), text(R.string.windowed_apps_detail)) {
                NxSwitch(s.windowedApps, text(R.string.windowed_apps)) { v -> store.update { it.copy(windowedApps = v) } }
            }
            SettingRow(text(R.string.restore_windows)) { NxSwitch(s.restoreWindows, text(R.string.restore_windows)) { v -> store.update { it.copy(restoreWindows = v) } } }
            SettingRow(text(R.string.landscape), text(R.string.landscape_detail)) {
                NxSwitch(s.orientation == Orientation.LANDSCAPE, text(R.string.landscape)) { v -> store.update { it.copy(orientation = if (v) Orientation.LANDSCAPE else Orientation.AUTO) } }
            }
        }
        Permissions()
        RootSection(s.rootMode)
        Shortcuts()
        About()
    }
}

@Composable
private fun Wallpapers(current: WallpaperStyle) {
    val context = LocalContext.current
    val container = LocalContainer.current
    val scope = rememberCoroutineScope()
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    val target = File(context.filesDir, CUSTOM_WALLPAPER)
                    val part = File(context.filesDir, "$CUSTOM_WALLPAPER.part")
                    val input = context.contentResolver.openInputStream(uri) ?: throw IOException("Cannot open the picture")
                    input.use { i -> part.outputStream().use { i.copyTo(it) } }
                    if (!part.renameTo(target)) throw IOException("Cannot store the picture")
                }
                container.settings.update { it.copy(wallpaper = WallpaperStyle.CUSTOM) }
            } catch (e: IOException) {
                container.desktop.report(e)
            }
        }
    }
    val names = listOf(
        WallpaperStyle.STRATA to R.string.wallpaper_strata,
        WallpaperStyle.MERIDIAN to R.string.wallpaper_meridian,
        WallpaperStyle.GRAPHITE to R.string.wallpaper_graphite,
        WallpaperStyle.CUSTOM to R.string.wallpaper_custom,
    )
    SettingRow(text(R.string.wallpaper)) {
        Box(Modifier.horizontalScroll(rememberScrollState())) {
            Segmented(names.map { (w, label) -> w to text(label) }, current) { w ->
                if (w == WallpaperStyle.CUSTOM) pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                else container.settings.update { it.copy(wallpaper = w) }
            }
        }
    }
}

@Composable
private fun Permissions() {
    val context = LocalContext.current
    val container = LocalContainer.current
    val desktop = container.desktop
    val resumes by desktop.resumes.collectAsStateWithLifecycle()
    val pkg = Uri.fromParts("package", context.packageName, null)
    val home = remember(resumes) { desktop.isHomeApp() }
    val files = remember(resumes) { container.files.hasFullAccess }
    val brightness = remember(resumes) { container.system.canSetBrightness }
    val notifications = remember(resumes) { NotificationListener.allowed(context) }
    val requestHome = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { desktop.resumes.value++ }

    @Composable
    fun row(title: Int, detail: Int, granted: Boolean, onAllow: () -> Unit) = SettingRow(text(title), text(detail)) {
        if (granted) Glyph(Icons.Check, tint = Palette.good) else NxButton(text(R.string.allow), onClick = onAllow)
    }
    Section(text(R.string.permissions)) {
        row(R.string.home_app, R.string.home_app_detail, home) {
            requestHome.launch(context.getSystemService(RoleManager::class.java).createRequestRoleIntent(RoleManager.ROLE_HOME))
        }
        row(R.string.permission_files, R.string.permission_files_detail, files) { desktop.start(Intent(AndroidSettings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, pkg)) }
        row(R.string.notifications, R.string.permission_notifications_detail, notifications) { desktop.start(Intent(AndroidSettings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) }
        row(R.string.brightness, R.string.permission_brightness_detail, brightness) { desktop.start(Intent(AndroidSettings.ACTION_MANAGE_WRITE_SETTINGS, pkg)) }
    }
}

@Composable
private fun RootSection(enabled: Boolean) {
    val container = LocalContainer.current
    val desktop = container.desktop
    val scope = rememberCoroutineScope()
    var checking by remember { mutableStateOf(false) }
    Section(text(R.string.root_title)) {
        SettingRow(text(R.string.root_mode), text(R.string.root_mode_detail)) {
            NxSwitch(enabled, text(R.string.root_mode)) { on ->
                if (checking) return@NxSwitch
                scope.launch {
                    checking = true
                    val ok = !on || container.root.available()
                    if (!on) container.root.close()
                    if (ok) container.settings.update { it.copy(rootMode = on) } else desktop.say(R.string.root_failed)
                    checking = false
                }
            }
        }
        if (enabled) {
            SettingRow(text(R.string.root_grant), text(R.string.root_grant_detail)) {
                NxButton(text(R.string.allow)) {
                    scope.launch {
                        desktop.say(if (container.root.grantPermissions()) R.string.done else R.string.root_failed)
                        desktop.resumes.value++
                    }
                }
            }
        }
    }
}

@Composable
private fun Shortcuts() = Section(text(R.string.keyboard)) {
    shortcutHelp.forEach { (label, key, modifiers) ->
        Row(Modifier.fillMaxWidth().padding(vertical = 5.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(text(label), Modifier.weight(1f))
            Text(keyName(key, modifiers), Modifier.clip(ControlShape).background(Palette.raised).padding(horizontal = 8.dp, vertical = 3.dp), style = Type.small)
        }
    }
}

private fun keyName(key: Int, modifiers: Int): String {
    val name = when (key) {
        android.view.KeyEvent.KEYCODE_ESCAPE -> "Esc"
        android.view.KeyEvent.KEYCODE_TAB -> "Tab"
        android.view.KeyEvent.KEYCODE_DPAD_LEFT -> "←"
        android.view.KeyEvent.KEYCODE_DPAD_RIGHT -> "→"
        else -> android.view.KeyEvent.keyCodeToString(key).removePrefix("KEYCODE_")
    }
    val ctrl = modifiers and android.view.KeyEvent.META_CTRL_ON != 0
    val alt = modifiers and android.view.KeyEvent.META_ALT_ON != 0
    return listOfNotNull("Ctrl".takeIf { ctrl }, "Alt".takeIf { alt }, name).joinToString("+")
}

@Composable
private fun About() {
    val container = LocalContainer.current
    var crash by remember { mutableStateOf(container.crashes.lastCrash) }
    Section(text(R.string.about)) {
        Text("NEXUS Desktop ${BuildConfig.VERSION_NAME}", color = Palette.muted)
        val c = crash ?: return@Section
        SettingRow(text(R.string.last_crash), text(R.string.last_crash_detail)) {
            NxButton(text(R.string.clear)) {
                container.crashes.clear()
                crash = null
            }
        }
        SelectionContainer {
            Text(c.take(3_000), Modifier.fillMaxWidth().clip(ControlShape).background(Palette.ink.copy(alpha = 0.6f)).padding(10.dp), style = Type.mono.copy(fontSize = Type.small.fontSize), color = Palette.muted)
        }
    }
}
