package dev.nexus.desktop.apps

import android.view.KeyEvent
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.nexus.desktop.Container
import dev.nexus.desktop.R
import dev.nexus.desktop.desktop.LocalContainer
import dev.nexus.desktop.desktop.Prompt
import dev.nexus.desktop.desktop.PromptAction
import dev.nexus.desktop.desktop.text
import dev.nexus.desktop.ui.EmptyState
import dev.nexus.desktop.ui.IconAction
import dev.nexus.desktop.ui.Icons
import dev.nexus.desktop.ui.Palette
import dev.nexus.desktop.ui.TrackTextInput
import dev.nexus.desktop.ui.Type
import dev.nexus.desktop.ui.accentColor
import dev.nexus.engine.EngineException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class EditorState(val path: String?, val text: String = "", val saved: String = "", val error: String? = null, val loading: Boolean = false) {
    val dirty get() = text != saved
}

class EditorViewModel(private val container: Container, path: String?) : ViewModel() {
    private val desktop = container.desktop
    private val mutable = MutableStateFlow(EditorState(path, loading = path != null))
    val state: StateFlow<EditorState> = mutable

    init {
        if (path != null) viewModelScope.launch {
            try {
                val file = container.engine.readText(path, MAX_BYTES)
                // Saving a file that was read only in part would cut off the rest.
                if (file.truncated) mutable.update { it.copy(loading = false, error = string(R.string.file_too_large)) }
                else mutable.value = EditorState(path, file.text, file.text)
            } catch (e: EngineException) {
                mutable.update { it.copy(loading = false, error = desktop.errorText(e)) }
            }
        }
    }

    fun edit(text: String) = mutable.update { it.copy(text = text) }

    fun save(then: () -> Unit = {}) {
        val s = mutable.value
        if (s.error != null || s.loading) return
        if (s.path != null) return write(s.path, then)
        val initial = "${string(R.string.untitled)}.txt"
        desktop.askName(string(R.string.save_in_documents), initial, string(R.string.save), initial.length - 4) { name ->
            viewModelScope.launch {
                try {
                    val dir = "${container.files.home}/Documents"
                    runCatching { container.files.createDir(container.files.home, "Documents") }
                    write(container.files.createFile(dir, name), then)
                } catch (e: EngineException) {
                    desktop.report(e)
                }
            }
        }
    }

    private fun write(path: String, then: () -> Unit) {
        val text = mutable.value.text
        viewModelScope.launch {
            try {
                container.engine.writeText(path, text)
                mutable.update { it.copy(path = path, saved = text) }
                then()
            } catch (e: EngineException) {
                desktop.report(e)
            }
        }
    }

    /** Called before the window closes; asks when there are unsaved changes. */
    fun mayClose(close: () -> Unit): Boolean {
        if (!mutable.value.dirty) return true
        desktop.ask(
            Prompt(
                string(R.string.unsaved_title),
                string(R.string.unsaved_text),
                actions = listOf(
                    PromptAction(string(R.string.discard), danger = true) { close() },
                    PromptAction(string(R.string.save), primary = true) { save(close) },
                ),
            ),
        )
        return false
    }

    private fun string(id: Int) = container.strings.getString(id)

    private companion object {
        const val MAX_BYTES = 1024 * 1024
    }
}

@Composable
fun Editor(windowId: Int, path: String?) {
    val container = LocalContainer.current
    val desktop = container.desktop
    val vm = viewModel { EditorViewModel(container, path) }
    val state by vm.state.collectAsStateWithLifecycle()
    val name = state.path?.substringAfterLast('/') ?: text(R.string.untitled)
    LaunchedEffect(name, state.dirty) { desktop.setContent(windowId, if (state.dirty) "$name •" else name, state.path) }
    DisposableEffect(windowId) {
        desktop.setCloseGuard(windowId) { vm.mayClose { desktop.forceClose(windowId) } }
        desktop.setKeyHandler(windowId) { e -> ((e.isCtrlPressed || e.isMetaPressed) && e.keyCode == KeyEvent.KEYCODE_S).also { if (it) vm.save() } }
        onDispose {
            desktop.setCloseGuard(windowId, null)
            desktop.setKeyHandler(windowId, null)
        }
    }
    state.error?.let { return EmptyState(Icons.Warning, it) }
    if (state.loading) return

    val source = remember { MutableInteractionSource() }
    val focused by source.collectIsFocusedAsState()
    TrackTextInput(focused)
    Column(Modifier.fillMaxSize().imePadding()) {
        Row(Modifier.fillMaxWidth().padding(4.dp), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            IconAction(Icons.FloppyDisk, text(R.string.save), enabled = state.dirty) { vm.save() }
            IconAction(Icons.FileText, text(R.string.new_file)) { desktop.open(dev.nexus.desktop.desktop.InternalApp.EDITOR) }
        }
        Box(Modifier.weight(1f).fillMaxWidth().background(Palette.ink.copy(alpha = 0.4f))) {
            BasicTextField(
                state.text,
                vm::edit,
                Modifier.fillMaxSize().testTag("editor").padding(14.dp),
                textStyle = Type.mono.copy(color = Palette.text),
                cursorBrush = SolidColor(accentColor),
                interactionSource = source,
            )
        }
        Row(Modifier.fillMaxWidth().height(28.dp).padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(text(R.string.editor_status, state.text.count { it == '\n' } + 1, state.text.length), style = Type.small, color = Palette.muted)
        }
    }
}
