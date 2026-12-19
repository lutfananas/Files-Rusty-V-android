package com.rustyfiles.android.ui

import com.rustyfiles.android.SHARE_NAME
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Archive
import androidx.compose.material.icons.rounded.Bolt
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.rustyfiles.android.R
import com.rustyfiles.android.ui.components.PillButton
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType

/** The first screen, as iOS apps greet: what the app does, then the one permission it cannot work without. */
@Composable
fun WelcomeScreen(onAllow: () -> Unit) {
    val c = Ios.colors
    Box(Modifier.fillMaxSize().background(c.background).windowInsetsPadding(WindowInsets.safeDrawing), contentAlignment = Alignment.Center) {
        Column(
            Modifier.widthIn(max = 480.dp).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 32.dp, vertical = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Box(
                Modifier.size(96.dp).shadow(16.dp, RoundedCornerShape(22.dp)).clip(RoundedCornerShape(22.dp))
                    .background(Brush.linearGradient(listOf(Color(0xFFFF8A3D), Color(0xFFE5500A)))),
                contentAlignment = Alignment.Center,
            ) {
                Icon(painterResource(R.drawable.ic_launcher_foreground), null, tint = Color.Unspecified, modifier = Modifier.size(96.dp))
            }
            Spacer(Modifier.height(24.dp))
            Text("Welcome to\nrustyfiles", style = IosType.largeTitle, color = c.label, textAlign = TextAlign.Center)
            Spacer(Modifier.height(32.dp))
            Feature(Icons.Rounded.Bolt, c.tint, "Never waits on the disk", "Folders, thumbnails and every copy run off the screen's thread.")
            Feature(Icons.Rounded.Archive, c.purple, "Archives open like folders", "zip, 7z, rar, iso and tar, with rustyfiles' own Rust engine.")
            Feature(Icons.Rounded.Wifi, c.blue, SHARE_NAME, "Send files to your Mac or PC like AirDrop: to rustyfiles there, or to any browser.")
            Spacer(Modifier.height(32.dp))
            Text(
                "rustyfiles needs access to all files to manage them. Nothing leaves your phone unless you send it.",
                style = IosType.footnote, color = c.secondaryLabel, textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(16.dp))
            PillButton("Allow Access to All Files", modifier = Modifier.fillMaxWidth(), onClick = onAllow)
        }
    }
}

@Composable
private fun Feature(icon: ImageVector, color: Color, title: String, text: String) {
    val c = Ios.colors
    Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.Start) {
        Icon(icon, null, tint = color, modifier = Modifier.size(34.dp))
        Spacer(Modifier.width(16.dp))
        Column {
            Text(title, style = IosType.headline, color = c.label)
            Text(text, style = IosType.subhead, color = c.secondaryLabel)
        }
    }
}
