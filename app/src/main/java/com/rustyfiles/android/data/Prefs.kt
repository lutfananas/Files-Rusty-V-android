package com.rustyfiles.android.data

import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import android.os.Environment
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import java.io.File

enum class ThemeMode { System, Light, Dark }
enum class ViewMode { List, Grid }

data class Settings(
    val theme: ThemeMode = ThemeMode.System,
    val showHidden: Boolean = false,
    val viewMode: ViewMode = ViewMode.List,
    val sort: SortOrder = SortOrder(),
    val ferryEnabled: Boolean = true,
    val ferryName: String = Build.MODEL ?: "Android",
    val ferryVisibility: Int = 1,
    val ferryAutoAcceptTrusted: Boolean = true,
    val ferryInbox: String = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), com.rustyfiles.android.SHARE_NAME).absolutePath,
    val favorites: List<String> = emptyList(),
)

object Prefs {
    /** Before the rename, received files went to Download/Ferry: keep using it where it already holds files. */
    @Suppress("DEPRECATION")
    private fun legacyInbox(): String? {
        val old = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "Ferry")
        return old.absolutePath.takeIf { old.isDirectory && !old.list().isNullOrEmpty() }
    }

    private lateinit var sp: SharedPreferences
    private val _settings = MutableStateFlow(Settings())
    val settings: StateFlow<Settings> = _settings

    fun init(context: Context) {
        if (::sp.isInitialized) return
        sp = context.getSharedPreferences("rustyfiles", Context.MODE_PRIVATE)
        val d = Settings()
        _settings.value = Settings(
            theme = ThemeMode.entries.getOrElse(sp.getInt("theme", 0)) { ThemeMode.System },
            showHidden = sp.getBoolean("hidden", false),
            viewMode = ViewMode.entries.getOrElse(sp.getInt("view", 0)) { ViewMode.List },
            sort = SortOrder(
                SortBy.entries.getOrElse(sp.getInt("sortBy", 0)) { SortBy.Name },
                sp.getBoolean("sortDesc", false),
                sp.getBoolean("foldersFirst", true),
            ),
            ferryEnabled = sp.getBoolean("ferry", true),
            ferryName = sp.getString("ferryName", null)?.takeIf { it.isNotBlank() } ?: d.ferryName,
            ferryVisibility = sp.getInt("ferryVis", 1),
            ferryAutoAcceptTrusted = sp.getBoolean("ferryAuto", true),
            ferryInbox = sp.getString("ferryInbox", null) ?: legacyInbox() ?: d.ferryInbox,
            favorites = sp.getString("favorites", "")!!.split('\n').filter { it.isNotBlank() },
        )
    }

    fun update(f: (Settings) -> Settings) {
        val s = f(_settings.value)
        _settings.value = s
        sp.edit()
            .putInt("theme", s.theme.ordinal)
            .putBoolean("hidden", s.showHidden)
            .putInt("view", s.viewMode.ordinal)
            .putInt("sortBy", s.sort.by.ordinal)
            .putBoolean("sortDesc", s.sort.descending)
            .putBoolean("foldersFirst", s.sort.foldersFirst)
            .putBoolean("ferry", s.ferryEnabled)
            .putString("ferryName", s.ferryName)
            .putInt("ferryVis", s.ferryVisibility)
            .putBoolean("ferryAuto", s.ferryAutoAcceptTrusted)
            .putString("ferryInbox", s.ferryInbox)
            .putString("favorites", s.favorites.joinToString("\n"))
            .apply()
    }
}
