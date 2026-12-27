package dev.nexus.desktop.apps

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.nexus.desktop.R
import dev.nexus.desktop.data.AppCategory
import dev.nexus.desktop.data.AppEntry
import dev.nexus.desktop.desktop.AppTile
import dev.nexus.desktop.desktop.LocalContainer
import dev.nexus.desktop.desktop.text
import dev.nexus.desktop.ui.EmptyState
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.NxTextField
import dev.nexus.desktop.ui.Segmented

private sealed interface Shown {
    data object All : Shown
    data object Favorites : Shown
    data class Of(val category: AppCategory) : Shown
}

/** Every installed app with search and categories. */
@Composable
fun AppCenter() {
    val container = LocalContainer.current
    val desktop = container.desktop
    val settings by container.settings.state.collectAsStateWithLifecycle()
    val apps by container.apps.apps.collectAsStateWithLifecycle()
    var query by remember { mutableStateOf("") }
    var shown by remember { mutableStateOf<Shown>(Shown.All) }
    val found by produceState(apps, query, apps) { value = container.apps.search(query) }
    val s = settings ?: return
    val visible: List<AppEntry> = when (val v = shown) {
        Shown.All -> found
        Shown.Favorites -> found.filter { it.key in s.favorites }
        is Shown.Of -> found.filter { it.category == v.category }
    }
    // Categories without apps would only be dead ends.
    val categories = AppCategory.entries.filter { c -> apps.any { it.category == c } }

    Column(Modifier.fillMaxSize()) {
        NxTextField(query, { query = it }, Modifier.fillMaxWidth().padding(start = 14.dp, end = 14.dp, top = 12.dp), text(R.string.search_apps), Icons.MagnifyingGlass) {
            visible.firstOrNull()?.let { desktop.launch(it.key) }
        }
        Box(Modifier.padding(horizontal = 14.dp, vertical = 10.dp).horizontalScroll(rememberScrollState())) {
            Segmented(
                listOf<Pair<Shown, String>>(Shown.All to text(R.string.all), Shown.Favorites to text(R.string.favorites)) +
                    categories.map { Shown.Of(it) to text(categoryLabel(it)) },
                shown,
            ) { shown = it }
        }
        if (visible.isEmpty()) {
            val favorites = shown == Shown.Favorites && query.isEmpty()
            EmptyState(
                if (favorites) Icons.Star else Icons.MagnifyingGlass,
                text(if (favorites) R.string.no_favorites else R.string.nothing_found),
                if (favorites) text(R.string.no_favorites_detail) else null,
            )
        } else {
            LazyVerticalGrid(GridCells.Adaptive(100.dp), Modifier.weight(1f), contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp)) {
                items(visible, key = { it.key }) { AppTile(desktop, s, it.key) }
            }
        }
    }
}

private fun categoryLabel(c: AppCategory) = when (c) {
    AppCategory.SOCIAL -> R.string.category_social
    AppCategory.PRODUCTIVITY -> R.string.category_productivity
    AppCategory.MEDIA -> R.string.category_media
    AppCategory.GAMES -> R.string.category_games
    AppCategory.MAPS -> R.string.category_maps
    AppCategory.NEWS -> R.string.category_news
    AppCategory.SYSTEM -> R.string.category_system
    AppCategory.OTHER -> R.string.category_other
}
