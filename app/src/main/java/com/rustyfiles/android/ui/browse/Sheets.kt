package com.rustyfiles.android.ui.browse

import com.rustyfiles.android.ui.components.dialogGlass
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.rustyfiles.android.core.ArchiveFormat
import com.rustyfiles.android.data.FileItem
import com.rustyfiles.android.data.FileRepository
import com.rustyfiles.android.data.Format
import com.rustyfiles.android.data.Operations
import com.rustyfiles.android.ui.components.BarButton
import com.rustyfiles.android.ui.components.Cell
import com.rustyfiles.android.ui.components.FileIcon
import com.rustyfiles.android.ui.components.IosSwitch
import com.rustyfiles.android.ui.components.Section
import com.rustyfiles.android.ui.components.Segmented
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

/** A page-sheet: rounded top, a bar with Cancel and a bold action, as iOS modal sheets. */
@Composable
fun PageSheet(title: String, onDismiss: () -> Unit, action: String? = null, actionEnabled: Boolean = true, onAction: () -> Unit = {}, content: @Composable () -> Unit) {
    val c = Ios.colors
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        dialogGlass(dim = 0.25f)
        Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.statusBars).padding(top = 12.dp), contentAlignment = Alignment.BottomCenter) {
            Column(
                Modifier.widthIn(max = 640.dp).fillMaxWidth().fillMaxSize().clip(RoundedCornerShape(topStart = 34.dp, topEnd = 34.dp)).background(c.background)
                    .windowInsetsPadding(WindowInsets.ime),
            ) {
                Box(Modifier.fillMaxWidth().height(64.dp).padding(horizontal = 14.dp)) {
                    Box(Modifier.align(Alignment.CenterStart)) { BarButton(if (action == null) "Done" else "Cancel", bold = action == null) { onDismiss() } }
                    Text(title, style = IosType.headline, color = c.label, modifier = Modifier.align(Alignment.Center), maxLines = 1)
                    if (action != null) Box(Modifier.align(Alignment.CenterEnd)) { BarButton(action, bold = true, enabled = actionEnabled) { onAction() } }
                }
                Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).windowInsetsPadding(WindowInsets.navigationBars)) {
                    Spacer(Modifier.height(8.dp))
                    content()
                }
            }
        }
    }
}

@Composable
fun InfoSheet(file: File, onDismiss: () -> Unit) {
    val c = Ios.colors
    var size by remember(file) { mutableStateOf<Pair<Long, Int>?>(null) }
    LaunchedEffect(file) { size = withContext(Dispatchers.IO) { FileRepository.measure(listOf(file)) } }
    val item = FileItem(file.name, file.absolutePath, file.isDirectory, file.length(), file.lastModified())
    PageSheet("Info", onDismiss) {
        Column(Modifier.fillMaxWidth().padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            FileIcon(item, 96.dp)
            Spacer(Modifier.height(12.dp))
            Text(file.name, style = IosType.title3, color = c.label)
            Text(if (file.isDirectory) "Folder" else FileRepository.mimeOf(file.name), style = IosType.subhead, color = c.secondaryLabel)
        }
        Section(header = "Information") {
            Cell("Size", value = size?.let { Format.size(it.first) } ?: "Calculating…")
            if (file.isDirectory) Cell("Contains", value = size?.let { Format.items(it.second) } ?: "…")
            Cell("Modified", value = Format.date(file.lastModified()))
            Cell("Where", subtitle = file.parent ?: "/")
            Cell("Readable", value = if (file.canRead()) "Yes" else "No")
            Cell("Writable", value = if (file.canWrite()) "Yes" else "No", divider = false)
        }
    }
}

/** Compress: name, format (rustyfiles' formats), level and an optional password (zip and 7z, AES-256). */
@Composable
fun CompressSheet(sources: List<File>, destDir: File, onDismiss: () -> Unit) {
    val c = Ios.colors
    val formats = listOf(ArchiveFormat.Zip, ArchiveFormat.SevenZ, ArchiveFormat.TarZst, ArchiveFormat.TarGz)
    var fmt by remember { mutableIntStateOf(0) }
    var level by remember { mutableIntStateOf(1) }
    val base = if (sources.size == 1) sources[0].nameWithoutExtension.ifEmpty { sources[0].name } else "Archive"
    var name by remember { mutableStateOf(base) }
    var protect by remember { mutableStateOf(false) }
    var password by remember { mutableStateOf("") }
    val format = formats[fmt]
    val canEncrypt = format.encrypts
    PageSheet("Compress", onDismiss, action = "Create", actionEnabled = name.isNotBlank() && (!protect || !canEncrypt || password.isNotEmpty()), onAction = {
        val dest = File(destDir, "${name.trim()}.${format.extension}")
        Operations.compress(sources, dest, format, listOf(1, 5, 9)[level], if (protect && canEncrypt) password else null)
        onDismiss()
    }) {
        Section(header = "Name", footer = "${if (sources.size == 1) "“${sources[0].name}”" else "${sources.size} items"} → ${destDir.name}") {
            Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                BasicTextField(name, { name = it }, singleLine = true, textStyle = IosType.body.copy(color = c.label), cursorBrush = SolidColor(c.tint), modifier = Modifier.weight(1f))
                Text(".${format.extension}", style = IosType.body, color = c.secondaryLabel)
            }
        }
        Section(header = "Format", footer = when (format) {
            ArchiveFormat.Zip -> "Opens everywhere."
            ArchiveFormat.SevenZ -> "Smallest files. A password also hides the names."
            ArchiveFormat.TarZst -> "Very fast, multi-threaded Zstandard."
            else -> "For Linux and macOS tools."
        }) {
            Box(Modifier.padding(12.dp)) { Segmented(formats.map { it.label }, fmt, { fmt = it }) }
        }
        Section(header = "Compression") {
            Box(Modifier.padding(12.dp)) { Segmented(listOf("Fast", "Normal", "Smallest"), level, { level = it }) }
        }
        AnimatedVisibility(canEncrypt) {
            Section(header = "Protection", footer = "AES-256. Without the password nobody can open the archive, and it can't be recovered.") {
                Cell("Password", divider = protect) { IosSwitch(protect, { protect = it }) }
                if (protect) {
                    Box(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
                        if (password.isEmpty()) Text("Required", style = IosType.body, color = c.tertiaryLabel)
                        BasicTextField(password, { password = it }, singleLine = true, textStyle = IosType.body.copy(color = c.label), cursorBrush = SolidColor(c.tint), visualTransformation = PasswordVisualTransformation(), modifier = Modifier.fillMaxWidth())
                    }
                }
            }
        }
        Text(
            "rustyfiles' archive engine (rf-archive)",
            style = IosType.caption.copy(fontWeight = FontWeight.Medium), color = c.tertiaryLabel,
            modifier = Modifier.fillMaxWidth().padding(16.dp), textAlign = androidx.compose.ui.text.style.TextAlign.Center,
        )
    }
}
