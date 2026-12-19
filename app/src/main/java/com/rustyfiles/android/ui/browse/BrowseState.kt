package com.rustyfiles.android.ui.browse

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File

/** Where a pane is: the Browse home, a folder, or a folder inside an archive. */
sealed interface Loc {
    val title: String

    data object Home : Loc {
        override val title = "Browse"
    }

    data class Folder(val path: String, val rootPath: String, val rootName: String) : Loc {
        override val title: String get() = if (path == rootPath) rootName else File(path).name
    }

    data class Archive(val archive: String, val inside: String = "") : Loc {
        override val title: String get() = if (inside.isEmpty()) File(archive).name else inside.trimEnd('/').substringAfterLast('/')
    }
}

/** One pane's back stack (the Browse tab has one; wide screens can show two side by side, as rustyfiles' dual panes). */
class BrowseStack(start: Loc = Loc.Home) {
    val stack = mutableStateListOf(start)
    val current: Loc get() = stack.last()
    val canGoBack: Boolean get() = stack.size > 1
    val previousTitle: String get() = if (stack.size > 1) stack[stack.size - 2].title else ""

    fun push(l: Loc) {
        if (stack.last() != l) stack.add(l)
    }

    fun pop() {
        if (stack.size > 1) stack.removeAt(stack.lastIndex)
    }

    fun popTo(index: Int) {
        while (stack.size > index + 1) stack.removeAt(stack.lastIndex)
    }

    fun reset(l: Loc) {
        stack.clear()
        stack.add(Loc.Home)
        if (l != Loc.Home) stack.add(l)
    }

    /** Opens a folder path, with the folders above it in the stack so Back walks up. */
    fun openPath(path: String, rootPath: String, rootName: String) {
        stack.clear()
        stack.add(Loc.Home)
        var p = File(path)
        val chain = ArrayDeque<String>()
        while (true) {
            chain.addFirst(p.absolutePath)
            if (p.absolutePath == rootPath) break
            p = p.parentFile ?: break
            if (!p.absolutePath.startsWith(rootPath)) break
        }
        if (chain.first() != rootPath) chain.addFirst(rootPath)
        chain.forEach { stack.add(Loc.Folder(it, rootPath, rootName)) }
    }
}

/** Copy / Cut, then Paste in another folder (as Files on iOS and rustyfiles do). */
object Clipboard {
    var files by mutableStateOf<List<File>>(emptyList())
        private set
    var move by mutableStateOf(false)
        private set

    fun set(f: List<File>, cut: Boolean) {
        files = f
        move = cut
    }

    fun clear() {
        files = emptyList()
    }
}
