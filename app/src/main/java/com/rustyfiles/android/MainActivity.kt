package com.rustyfiles.android

import android.Manifest
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.core.content.IntentCompat
import androidx.lifecycle.lifecycleScope
import com.rustyfiles.android.data.Prefs
import com.rustyfiles.android.ferry.FerryManager
import com.rustyfiles.android.ui.AppRoot
import com.rustyfiles.android.ui.Shell
import com.rustyfiles.android.ui.WelcomeScreen
import com.rustyfiles.android.ui.theme.RustyTheme
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val hasAllFiles = mutableStateOf(false)
    private val tabRequest = mutableStateOf<String?>(null)
    private val shared = mutableStateOf<List<String>?>(null)

    private val askPermissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        FerryManager.localNetworkChanged()
    }

    /** From the Ferry screen. Once denied twice Android stops asking: then the app's settings page is the only way. */
    private val askLocalNetwork = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) FerryManager.localNetworkChanged()
        else if (!shouldShowRequestPermissionRationale(FerryManager.LOCAL_NETWORK_PERMISSION)) {
            startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        handle(intent)
        setContent {
            val settings by Prefs.settings.collectAsState()
            val access by hasAllFiles
            RustyTheme(settings.theme) {
                if (!access) {
                    WelcomeScreen(onAllow = ::openAllFilesSettings)
                } else {
                    AppRoot(
                        shell = Shell(
                            hasAllFiles = access,
                            requestAllFiles = ::openAllFilesSettings,
                            requestNotifications = ::openNotificationSettings,
                            requestLocalNetwork = { askLocalNetwork.launch(FerryManager.LOCAL_NETWORK_PERMISSION) },
                        ),
                        tabRequest = tabRequest.value,
                        shared = shared.value,
                        onSharedHandled = { shared.value = null },
                    )
                }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        val had = hasAllFiles.value
        hasAllFiles.value = Environment.isExternalStorageManager()
        if (hasAllFiles.value && !had) firstRun()
        // back from the app's settings, where local network access may have been allowed
        else if (hasAllFiles.value) FerryManager.localNetworkChanged()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    /** Once access is there: the runtime permissions Ferry wants (notifications for offers; local network on Android 17), then Ferry. */
    private fun firstRun() {
        val wanted = buildList {
            if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
            if (Build.VERSION.SDK_INT >= 37 && Prefs.settings.value.ferryEnabled) add(FerryManager.LOCAL_NETWORK_PERMISSION)
        }.filter { checkSelfPermission(it) != android.content.pm.PackageManager.PERMISSION_GRANTED }
        if (wanted.isNotEmpty()) askPermissions.launch(wanted.toTypedArray())
        else if (Prefs.settings.value.ferryEnabled) FerryManager.start()
    }

    private fun handle(intent: Intent?) {
        intent ?: return
        intent.getStringExtra(EXTRA_TAB)?.let { tabRequest.value = it }
        val uris: List<Uri> = when (intent.action) {
            Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
            Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java) ?: emptyList()
            else -> emptyList()
        }
        if (uris.isNotEmpty()) {
            lifecycleScope.launch {
                val paths = FerryManager.stage(this@MainActivity, uris)
                if (paths.isNotEmpty()) shared.value = paths
            }
        }
    }

    private fun openAllFilesSettings() {
        try {
            startActivity(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$packageName")))
        } catch (e: Exception) {
            startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
        }
    }

    private fun openNotificationSettings() {
        startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName))
    }

    companion object {
        const val EXTRA_TAB = "tab"
    }
}
