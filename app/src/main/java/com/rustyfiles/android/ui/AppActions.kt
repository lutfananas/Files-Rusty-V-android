package com.rustyfiles.android.ui

import androidx.compose.runtime.staticCompositionLocalOf
import java.io.File

/** What any screen can ask of the app's shell: sheets and dialogs that sit above every tab. */
class AppActions(
    val preview: (File) -> Unit,
    val sendWithFerry: (List<String>) -> Unit,
    /** For a Mac or PC without rustyfiles: share through a page its browser opens. */
    val shareWithBrowser: (List<String>) -> Unit,
    val info: (File) -> Unit,
    val compress: (List<File>, File) -> Unit,
    val showInBrowse: (String) -> Unit,
)

val LocalAppActions = staticCompositionLocalOf<AppActions> { error("no AppActions") }
