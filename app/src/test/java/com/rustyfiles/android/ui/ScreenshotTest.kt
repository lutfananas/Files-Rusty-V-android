package com.rustyfiles.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.hasText
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.padding
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import com.rustyfiles.android.data.Prefs
import com.rustyfiles.android.data.ThemeMode
import com.rustyfiles.android.data.ViewMode
import com.rustyfiles.android.ferry.FerryManager
import com.rustyfiles.android.ferry.FerryState
import com.rustyfiles.android.ferry.Offer
import com.rustyfiles.android.ferry.Peer
import com.rustyfiles.android.ferry.Transfer
import com.rustyfiles.android.ui.browse.BrowsePane
import com.rustyfiles.android.ui.browse.BrowseStack
import com.rustyfiles.android.ui.browse.Loc
import com.rustyfiles.android.ui.ferry.OfferCard
import com.rustyfiles.android.ui.theme.RustyTheme
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/**
 * The main screens drawn on the JVM (Robolectric native graphics) into app/build/outputs/roborazzi: a look at the interface
 * without a device. The native engine is not loaded here; the screens get their data from files and a Ferry state set by hand.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [37], qualifiers = "w393dp-h852dp-xxhdpi")
class ScreenshotTest {
    @get:Rule
    val rule = createComposeRule()

    private val out = "build/outputs/roborazzi"
    private lateinit var root: File

    private val shell = Shell(true, {}, {}, {})

    @Before
    fun setUp() {
        val ctx = ApplicationProvider.getApplicationContext<android.content.Context>()
        Prefs.init(ctx)
        Prefs.update { it.copy(theme = ThemeMode.Light, viewMode = ViewMode.List, ferryName = "Pixel 10 Pro") }
        root = File(ctx.filesDir, "Phone").apply { deleteRecursively(); mkdirs() }
        fun file(path: String, bytes: Int) = File(root, path).apply { parentFile!!.mkdirs(); writeBytes(ByteArray(bytes)); setLastModified(1_766_100_000_000) }
        file("Projects/rustyfiles/notes.md", 12_400)
        file("Projects/site/index.html", 3_000)
        file("Camera/IMG_2041.jpg", 3_400_000)
        file("Music/Night Drive.flac", 31_000_000)
        File(root, "Documents").mkdirs()
        file("Download/Quarterly report.pdf", 845_000)
        file("Download/photos-2026.zip", 125_000_000)
        file("Download/rustyfiles-android.apk", 21_800_000)
        file("Download/ubuntu-26.04-desktop.iso", 6_200_000_000.toInt().coerceAtMost(4096))
        file("Download/budget.xlsx", 48_000)
        file("Download/main.rs", 9_000)
        file("Download/Holiday video.mp4", 92_000_000)
        File(root, "Download/iShareXO").mkdirs()
    }

    private fun shoot(name: String, wait: String? = null, content: @Composable () -> Unit) {
        rule.setContent { content() }
        if (wait != null) rule.waitUntil(5_000) { rule.onAllNodes(hasText(wait, substring = true, ignoreCase = true)).fetchSemanticsNodes().isNotEmpty() }
        rule.waitForIdle()
        rule.onRoot().captureRoboImage("$out/$name.png")
    }

    private fun peers() = listOf(
        Peer("a1b2c3d4e5f6a7b8c9d0", "Özer's PC", "windows", true, "ethernet", 112_000_000, "measured", 2),
        Peer("f0e1d2c3b4a5f6e7d8c9", "MacBook Air", "macos", false, "wifi", 48_000_000, "link", 5),
        Peer("0a1b2c3d4e5f60718293", "Lab Server", "linux", false, "ethernet", 0, "unknown", 0),
        Peer("99887766554433221100", "Galaxy Tab", "Android", false, "wifi", 0, "unknown", 0),
    )

    @Test
    fun welcome() = shoot("01-welcome") { RustyTheme(ThemeMode.Light) { WelcomeScreen {} } }

    @Test
    fun browseHome() = shoot("02-browse-home", "Locations") {
        RustyTheme(ThemeMode.Light) {
            androidx.compose.runtime.CompositionLocalProvider(LocalAppActions provides AppActions({}, {}, {}, {}, { _, _ -> }, {})) {
                BrowsePane(BrowseStack(), 0.dp)
            }
        }
    }

    @Test
    fun folderList() = shoot("03-folder-list", "budget") {
        RustyTheme(ThemeMode.Light) {
            androidx.compose.runtime.CompositionLocalProvider(LocalAppActions provides AppActions({}, {}, {}, {}, { _, _ -> }, {})) {
                val s = BrowseStack().apply { openPath(File(root, "Download").path, root.path, "On My Phone") }
                BrowsePane(s, 0.dp)
            }
        }
    }

    @Test
    fun folderGridDark() {
        Prefs.update { it.copy(theme = ThemeMode.Dark, viewMode = ViewMode.Grid) }
        shoot("04-folder-grid-dark", "budget") {
            RustyTheme(ThemeMode.Dark) {
                androidx.compose.runtime.CompositionLocalProvider(LocalAppActions provides AppActions({}, {}, {}, {}, { _, _ -> }, {})) {
                    val s = BrowseStack().apply { openPath(File(root, "Download").path, root.path, "On My Phone") }
                    BrowsePane(s, 0.dp)
                }
            }
        }
    }

    @Test
    fun ferry() {
        FerryManager.showForTest(
            FerryState(
                running = true, ready = true, myId = "5f3a9c0e1b2d4f6a8c7e", fingerprint = "5f3a9c0e1b2d4f6a8c7e11223344556677889900aabbccddeeff00112233",
                port = 52114, visibility = 2, peers = peers(), trusted = peers().take(1),
                transfers = listOf(
                    Transfer(7, true, "Özer's PC", "Holiday video.mp4", done = 61_000_000, total = 92_000_000),
                    Transfer(5, false, "MacBook Air", "Slides and 2 more", done = 4_000_000, total = 4_000_000, finished = true, ok = true),
                ),
            )
        )
        shoot("05-ferry", "Nearby") { RustyTheme(ThemeMode.Light) { AppRoot(shell, "ferry", null) {} } }
    }

    @Test
    fun ferryNothingFound() {
        FerryManager.showForTest(FerryState(running = true, ready = true, myId = "5f3a9c0e1b2d4f6a8c7e", port = 52114, address = "192.168.1.34", visibility = 2))
        shoot("10-ferry-empty", "Looking for devices") { RustyTheme(ThemeMode.Light) { AppRoot(shell, "ferry", null) {} } }
    }

    @Test
    fun browserShare() {
        com.rustyfiles.android.share.WebShare.showForTest(
            com.rustyfiles.android.share.WebShare.State(
                running = true, url = "http://192.168.1.34:8800/k7m2qd", downloads = 2,
                items = listOf(java.io.File(root, "Documents/budget.xlsx"), java.io.File(root, "Pictures")),
                received = listOf(java.io.File(root, "Documents/notes.txt")),
            )
        )
        shoot("11-browser-share", "Open on your Mac") {
            RustyTheme(ThemeMode.Light) {
                androidx.compose.runtime.CompositionLocalProvider(LocalAppActions provides AppActions({}, {}, {}, {}, { _, _ -> }, {})) {
                    com.rustyfiles.android.ui.share.WebShareSheet(emptyList(), {}, autoStart = false)
                }
            }
        }
    }

    @Test
    fun browserReceive() {
        com.rustyfiles.android.share.WebShare.showForTest(com.rustyfiles.android.share.WebShare.State(running = true, url = "http://192.168.1.34:8800/k7m2qd"))
        shoot("13-browser-receive", "Receive from your Mac") {
            RustyTheme(ThemeMode.Dark) {
                androidx.compose.runtime.CompositionLocalProvider(LocalAppActions provides AppActions({}, {}, {}, {}, { _, _ -> }, {})) {
                    com.rustyfiles.android.ui.share.WebShareSheet(emptyList(), {}, autoStart = false)
                }
            }
        }
    }

    @Test
    fun ferryOffer() {
        FerryManager.showForTest(
            FerryState(
                running = true, ready = true, visibility = 2, peers = peers(),
                offers = listOf(Offer(3, 9, "f0e1d2c3b4a5f6e7d8c9", "MacBook Air", "macos", false, listOf("Design review", "logo.svg"), 14, 58_000_000)),
            )
        )
        shoot("06-ferry-offer", "would like to share") { RustyTheme(ThemeMode.Dark) { AppRoot(shell, "ferry", null) {} } }
    }

    @Test
    fun settings() = shoot("07-settings", "Appearance") { RustyTheme(ThemeMode.Light) { AppRoot(shell, "settings", null) {} } }

    @Test
    @Config(sdk = [37], qualifiers = "w1280dp-h800dp-land-xhdpi")
    fun tabletDualPane() {
        FerryManager.showForTest(FerryState())
        shoot("08-tablet", "Locations") { RustyTheme(ThemeMode.Light) { AppRoot(shell, "browse", null) {} } }
    }

    @Test
    fun offerCardAlone() = shoot("09-offer-card") {
        RustyTheme(ThemeMode.Light) {
            Box(Modifier.fillMaxSize().background(Color(0xFFF2F2F7)).padding(24.dp), contentAlignment = Alignment.Center) {
                OfferCard("Özer's PC", "a1b2", "windows", true, "rustyfiles-1.3.1.zip", "1 file · 24.6 MB", {}, {})
            }
        }
    }
}
