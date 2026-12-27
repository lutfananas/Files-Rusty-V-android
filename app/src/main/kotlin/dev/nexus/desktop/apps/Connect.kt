package dev.nexus.desktop.apps

import android.content.Intent
import android.provider.Settings as AndroidSettings
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.nexus.desktop.R
import dev.nexus.desktop.data.DisplayEntry
import dev.nexus.desktop.desktop.LocalContainer
import dev.nexus.desktop.desktop.text
import dev.nexus.desktop.ui.ControlShape
import dev.nexus.desktop.ui.Glyph
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.NxButton
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.Section
import dev.nexus.desktop.ui.SettingRow
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.accentColor
import kotlinx.coroutines.launch

/** Guides through showing the desktop on a Mac or on a wireless display. */
@Composable
fun Connect() {
    val context = LocalContext.current
    val container = LocalContainer.current
    val desktop = container.desktop
    val scope = rememberCoroutineScope()
    val resumes by desktop.resumes.collectAsStateWithLifecycle()
    val here by desktop.display.collectAsStateWithLifecycle()
    val displays by container.displays.displays.collectAsStateWithLifecycle()
    val settings by container.settings.state.collectAsStateWithLifecycle()
    val resolver = context.contentResolver
    val developer = remember(resumes) { AndroidSettings.Global.getInt(resolver, AndroidSettings.Global.DEVELOPMENT_SETTINGS_ENABLED, 0) == 1 }
    val debugging = remember(resumes) { AndroidSettings.Global.getInt(resolver, AndroidSettings.Global.ADB_ENABLED, 0) == 1 }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(20.dp)) {
        Section(text(R.string.mac_title)) {
            Text(text(if (here != 0) R.string.mac_active else R.string.mac_intro), Modifier.padding(bottom = 12.dp), color = Palette.muted)
            Step(1, text(R.string.mac_step_debugging), debugging) {
                if (!debugging) {
                    NxButton(text(R.string.open_settings)) {
                        // Developer options do not exist until the build number was tapped seven times.
                        desktop.start(Intent(if (developer) AndroidSettings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS else AndroidSettings.ACTION_DEVICE_INFO_SETTINGS))
                    }
                }
            }
            if (!developer) Hint(text(R.string.mac_hint_developer))
            Step(2, text(R.string.mac_step_install), null)
            Command("brew install scrcpy && brew install --cask android-platform-tools")
            Step(3, text(R.string.mac_step_run), here != 0)
            Command("scrcpy --new-display=2560x1600/320 --start-app=${context.packageName} --mouse-bind=++++ -f")
            Hint(text(R.string.mac_hint_script))
            Hint(text(R.string.mac_hint_monitoring))
        }
        Section(text(R.string.floating_title)) {
            Text(text(if (container.displays.freeform) R.string.floating_supported else R.string.floating_unsupported), color = Palette.muted)
            if (settings?.rootMode == true) {
                Row(Modifier.padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    NxButton(text(R.string.floating_enable)) {
                        scope.launch { desktop.say(if (container.root.setFreeform(true)) R.string.restart_needed else R.string.root_failed) }
                    }
                    NxButton(text(R.string.floating_reset)) {
                        scope.launch { desktop.say(if (container.root.setFreeform(false)) R.string.restart_needed else R.string.root_failed) }
                    }
                }
            }
        }
        Section(text(R.string.displays)) {
            displays.forEach { DisplayRow(it, it.id == here, desktop.canMoveTo(it.id)) { desktop.moveTo(it.id) } }
        }
        Section(text(R.string.wireless_title)) {
            Text(text(R.string.wireless_text), Modifier.padding(bottom = 10.dp), color = Palette.muted)
            NxButton(text(R.string.wireless_open), icon = Icons.Screencast) { desktop.start(Intent(AndroidSettings.ACTION_CAST_SETTINGS)) }
        }
    }
}

@Composable
private fun DisplayRow(d: DisplayEntry, current: Boolean, allowed: Boolean, onMove: () -> Unit) {
    val kind = if (d.builtIn) R.string.display_phone else if (d.extended) R.string.display_extended else R.string.display_mirror
    SettingRow(d.name, "${d.width} × ${d.height}, ${d.dpi} dpi, ${d.refreshRate.toInt()} Hz. ${text(kind)}") {
        when {
            current -> Text(text(R.string.display_current), style = Type.small, color = accentColor)
            allowed && (d.builtIn || d.extended) -> NxButton(text(R.string.display_use), onClick = onMove)
        }
    }
}

@Composable
private fun Step(number: Int, label: String, done: Boolean?, action: @Composable () -> Unit = {}) = Row(
    Modifier.fillMaxWidth().padding(vertical = 6.dp),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(12.dp),
) {
    if (done == true) Glyph(Icons.Check, tint = Palette.good) else Text("$number", Modifier.width(18.dp), style = Type.strong, color = accentColor)
    Text(label, Modifier.weight(1f))
    action()
}

@Composable
private fun Hint(label: String) = Text(label, Modifier.padding(start = 30.dp, bottom = 6.dp), style = Type.small, color = Palette.muted)

@Composable
private fun Command(command: String) = SelectionContainer(Modifier.padding(start = 30.dp, bottom = 6.dp)) {
    Text(command, Modifier.clip(ControlShape).background(Palette.ink.copy(alpha = 0.6f)).padding(horizontal = 10.dp, vertical = 7.dp), style = Type.mono)
}
