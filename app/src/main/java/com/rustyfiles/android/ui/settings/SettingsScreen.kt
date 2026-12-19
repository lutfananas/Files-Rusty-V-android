package com.rustyfiles.android.ui.settings

import com.rustyfiles.android.SHARE_NAME
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings as AndroidSettings
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Archive
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.Code
import androidx.compose.material.icons.rounded.DarkMode
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.Inbox
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.Notifications
import androidx.compose.material.icons.rounded.Person
import androidx.compose.material.icons.rounded.Security
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.rustyfiles.android.BuildConfig
import com.rustyfiles.android.core.RustyCore
import com.rustyfiles.android.data.Prefs
import com.rustyfiles.android.data.ThemeMode
import com.rustyfiles.android.ferry.FerryManager
import com.rustyfiles.android.ui.components.AlertButton
import com.rustyfiles.android.ui.components.Cell
import com.rustyfiles.android.ui.components.IosAlert
import com.rustyfiles.android.ui.components.IosSwitch
import com.rustyfiles.android.ui.components.LargeTitle
import com.rustyfiles.android.ui.components.NavBar
import com.rustyfiles.android.ui.components.Section
import com.rustyfiles.android.ui.components.Segmented
import com.rustyfiles.android.ui.components.SettingsIcon
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType

@Composable
fun SettingsScreen(bottomPadding: Dp, hasAllFiles: Boolean, onAllFiles: () -> Unit, onNotifications: () -> Unit) {
    val ctx = LocalContext.current
    val c = Ios.colors
    val s by Prefs.settings.collectAsState()
    val list = rememberLazyListState()
    val collapsed by remember { derivedStateOf { list.firstVisibleItemIndex > 0 || list.firstVisibleItemScrollOffset > 90 } }
    var editName by remember { mutableStateOf<String?>(null) }
    val engine = remember { runCatching { RustyCore.version() }.getOrDefault("not loaded") }

    Column(Modifier.fillMaxSize().background(c.background)) {
        NavBar("Settings", collapsed)
        LazyColumn(state = list, modifier = Modifier.weight(1f)) {
            item { LargeTitle("Settings") }
            item {
                Section(header = "Access", footer = if (hasAllFiles) null else "rustyfiles is a file manager: it needs access to all files to show and change them.") {
                    Cell(
                        "All Files Access",
                        icon = { SettingsIcon(Icons.Rounded.Security, if (hasAllFiles) c.green else c.red) },
                        value = if (hasAllFiles) "Allowed" else "Not allowed",
                        chevron = true,
                        onClick = onAllFiles,
                    )
                    Cell("Notifications", icon = { SettingsIcon(Icons.Rounded.Notifications, c.red) }, chevron = true, divider = false, onClick = onNotifications)
                }
            }
            item {
                Section(header = "Appearance") {
                    Cell("Theme", icon = { SettingsIcon(Icons.Rounded.DarkMode, c.indigo) }, divider = false)
                    Box(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 12.dp)) {
                        Segmented(listOf("Automatic", "Light", "Dark"), s.theme.ordinal, { i -> Prefs.update { it.copy(theme = ThemeMode.entries[i]) } })
                    }
                }
            }
            item {
                Section(header = "Files") {
                    Cell("Show Hidden Files", icon = { SettingsIcon(Icons.Rounded.Visibility, c.gray) }) { IosSwitch(s.showHidden, { v -> Prefs.update { it.copy(showHidden = v) } }) }
                    Cell("Folders First", icon = { SettingsIcon(Icons.Rounded.Folder, c.folder) }, divider = false) {
                        IosSwitch(s.sort.foldersFirst, { v -> Prefs.update { it.copy(sort = it.sort.copy(foldersFirst = v)) } })
                    }
                }
            }
            item {
                Section(header = SHARE_NAME, footer = "$SHARE_NAME sends files between this phone and rustyfiles on the same network (where it is called Ferry), encrypted end to end (QUIC, TLS 1.3), like AirDrop.") {
                    Cell(SHARE_NAME, icon = { SettingsIcon(Icons.Rounded.Wifi, c.tint) }) {
                        IosSwitch(s.ferryEnabled, { v ->
                            Prefs.update { it.copy(ferryEnabled = v) }
                            if (v) FerryManager.start() else FerryManager.stop()
                        })
                    }
                    Cell("Device Name", icon = { SettingsIcon(Icons.Rounded.Person, c.blue) }, value = s.ferryName, chevron = true, onClick = { editName = s.ferryName })
                    Cell("Accept from Paired Devices", subtitle = "Without asking, into the inbox", icon = { SettingsIcon(Icons.Rounded.CheckCircle, c.green) }) {
                        IosSwitch(s.ferryAutoAcceptTrusted, { v ->
                            Prefs.update { it.copy(ferryAutoAcceptTrusted = v) }
                            if (s.ferryEnabled) FerryManager.restart()
                        })
                    }
                    Cell("Inbox", icon = { SettingsIcon(Icons.Rounded.Inbox, c.purple) }, subtitle = s.ferryInbox, divider = false)
                }
            }
            item {
                Section(header = "About") {
                    Cell("Version", icon = { SettingsIcon(Icons.Rounded.Info, c.gray) }, value = BuildConfig.VERSION_NAME)
                    Cell("Android", icon = { SettingsIcon(Icons.Rounded.Code, c.green) }, value = "${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})")
                    Cell("Engine", icon = { SettingsIcon(Icons.Rounded.Archive, c.tint) }, subtitle = engine)
                    Cell("rustyfiles on GitHub", icon = { SettingsIcon(Icons.Rounded.Code, c.label) }, chevron = true, divider = false, onClick = {
                        ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://github.com/gelenmedya/rustyfiles")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                    })
                }
            }
            item {
                Text(
                    "An Android port of rustyfiles (MIT). Its archive engine and $SHARE_NAME (Ferry) are the original Rust crates.",
                    style = IosType.footnote, color = c.tertiaryLabel, textAlign = TextAlign.Center,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 32.dp),
                )
                Spacer(Modifier.height(bottomPadding + 24.dp))
            }
        }
    }
    editName?.let { n ->
        IosAlert(
            "Device Name", "How other devices see this phone in $SHARE_NAME.",
            field = n, onFieldChange = { editName = it },
            buttons = listOf(AlertButton("Cancel") {}, AlertButton("Save", bold = true) {
                val v = n.trim().take(60)
                if (v.isNotEmpty()) {
                    Prefs.update { it.copy(ferryName = v) }
                    if (s.ferryEnabled) FerryManager.restart()
                }
            }),
            onDismiss = { editName = null },
        )
    }
}
