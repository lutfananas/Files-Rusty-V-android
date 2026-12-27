package dev.nexus.desktop.ui

import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitLongPressOrCancellation
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.GenericShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.isCtrlPressed
import androidx.compose.ui.input.pointer.isMetaPressed
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.isShiftPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.sign
import kotlin.math.sin

val ControlShape = RoundedCornerShape(10.dp)
val PanelShape = RoundedCornerShape(22.dp)

/** Rounded square whose sides run into the corners without a visible joint, for app icons. */
val IconShape = GenericShape { size, _ ->
    val steps = 72
    for (i in 0..steps) {
        val t = 2 * PI * i / steps
        // Superellipse of the fifth degree.
        fun along(v: Double) = (sign(v) * abs(v).pow(2 / 5.0)).toFloat() / 2 + 0.5f
        val x = along(cos(t)) * size.width
        val y = along(sin(t)) * size.height
        if (i == 0) moveTo(x, y) else lineTo(x, y)
    }
    close()
}

/** Told whether a text field is active, so that single-key shortcuts do not steal typing. */
val LocalTextInputTracker = compositionLocalOf<(Any, Boolean) -> Unit> { { _, _ -> } }

@Composable
fun Glyph(icon: ImageVector, modifier: Modifier = Modifier, size: Dp = 18.dp, tint: Color = Palette.text) =
    Icon(icon, contentDescription = null, modifier = modifier.size(size), tint = tint)

@Composable
fun IconAction(
    icon: ImageVector,
    label: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    active: Boolean = false,
    size: Dp = 36.dp,
    onClick: () -> Unit,
) {
    Box(
        modifier
            .size(size)
            .clip(ControlShape)
            .background(if (active) accentColor.copy(alpha = 0.16f) else Color.Transparent)
            .clickable(enabled = enabled, onClickLabel = label, onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Glyph(icon, tint = if (!enabled) Palette.muted.copy(alpha = 0.45f) else if (active) accentColor else Palette.text)
    }
}

@Composable
fun NxButton(
    text: String,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    primary: Boolean = false,
    danger: Boolean = false,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    val fill = if (primary) accentColor else if (danger) Palette.danger else Palette.raised
    val ink = if (primary || danger) Palette.ink else Palette.text
    val fade = if (enabled) 1f else 0.4f
    Row(
        modifier
            .heightIn(min = 36.dp)
            .clip(ControlShape)
            .background(fill.copy(alpha = fade))
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) Glyph(icon, size = 16.dp, tint = ink.copy(alpha = fade))
        Text(text, style = Type.strong, color = ink.copy(alpha = fade), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
fun NxTextField(
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    hint: String = "",
    icon: ImageVector? = null,
    autoFocus: Boolean = false,
    /** Selects this many leading characters once, such as a file name without its extension. */
    preselect: Int = 0,
    style: TextStyle = Type.body,
    onSubmit: () -> Unit = {},
) {
    val source = remember { MutableInteractionSource() }
    val focused by source.collectIsFocusedAsState()
    val requester = remember { FocusRequester() }
    TrackTextInput(focused)
    if (autoFocus) LaunchedEffect(Unit) { requester.requestFocus() }
    var field by remember { mutableStateOf(TextFieldValue(value, TextRange(0, preselect))) }
    if (field.text != value) field = TextFieldValue(value, TextRange(value.length))
    BasicTextField(
        value = field,
        onValueChange = { field = it; if (it.text != value) onChange(it.text) },
        modifier = modifier.focusRequester(requester).semantics { if (hint.isNotEmpty()) contentDescription = hint },
        singleLine = true,
        textStyle = style.copy(color = Palette.text),
        cursorBrush = SolidColor(accentColor),
        interactionSource = source,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { onSubmit() }),
    ) { inner ->
        Row(
            Modifier
                .heightIn(min = 36.dp)
                .clip(ControlShape)
                .background(Palette.ink.copy(alpha = 0.55f))
                .border(1.dp, if (focused) accentColor else Palette.line, ControlShape)
                .padding(horizontal = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (icon != null) Glyph(icon, size = 16.dp, tint = Palette.muted)
            Box(Modifier.weight(1f)) {
                if (value.isEmpty()) Text(hint, style = style, color = Palette.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                inner()
            }
        }
    }
}

@Composable
fun TrackTextInput(focused: Boolean) {
    val tracker = LocalTextInputTracker.current
    val token = remember { Any() }
    DisposableEffect(focused) {
        tracker(token, focused)
        onDispose { tracker(token, false) }
    }
}

@Composable
fun SettingRow(title: String, detail: String? = null, modifier: Modifier = Modifier, trailing: @Composable () -> Unit) {
    Row(
        modifier.fillMaxWidth().padding(vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = Type.strong)
            if (detail != null) Text(detail, style = Type.small, color = Palette.muted)
        }
        trailing()
    }
}

@Composable
fun NxSwitch(checked: Boolean, label: String, onChange: (Boolean) -> Unit) = Switch(
    checked = checked,
    onCheckedChange = onChange,
    modifier = Modifier.semantics { contentDescription = label },
    colors = SwitchDefaults.colors(
        checkedThumbColor = Palette.ink,
        checkedTrackColor = accentColor,
        uncheckedThumbColor = Palette.muted,
        uncheckedTrackColor = Palette.raised,
        uncheckedBorderColor = Palette.line,
    ),
)

/** Mutually exclusive choices shown side by side. */
@Composable
fun <T> Segmented(options: List<Pair<T, String>>, selected: T, modifier: Modifier = Modifier, onSelect: (T) -> Unit) {
    Row(modifier.clip(ControlShape).background(Palette.ink.copy(alpha = 0.55f)).padding(2.dp)) {
        options.forEach { (value, label) ->
            val on = value == selected
            Text(
                label,
                Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .background(if (on) Palette.raised else Color.Transparent)
                    .clickable { onSelect(value) }
                    .padding(horizontal = 12.dp, vertical = 7.dp),
                style = Type.small,
                color = if (on) accentColor else Palette.muted,
                maxLines = 1,
            )
        }
    }
}

/** Horizontal level: slider when [onChange] is given, meter otherwise. */
@Composable
fun Level(value: Float, label: String, modifier: Modifier = Modifier, color: Color = accentColor, onChange: ((Float) -> Unit)? = null) {
    val change by rememberUpdatedState(onChange)
    val input = if (onChange == null) Modifier else Modifier.pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown()
            fun report(x: Float) = change?.invoke((x / size.width).coerceIn(0f, 1f))
            report(down.position.x)
            down.consume()
            while (true) {
                val c = awaitPointerEvent().changes.find { it.id == down.id } ?: break
                if (!c.pressed) break
                report(c.position.x)
                c.consume()
            }
        }
    }
    Box(
        modifier
            .fillMaxWidth()
            .height(if (onChange == null) 6.dp else 28.dp)
            .semantics { contentDescription = label }
            .then(input)
            .drawBehind {
                val h = 6.dp.toPx()
                val top = Offset(0f, (size.height - h) / 2)
                val r = CornerRadius(h / 2)
                drawRoundRect(Palette.text.copy(alpha = 0.12f), top, Size(size.width, h), r)
                val x = size.width * value.coerceIn(0f, 1f)
                if (x > 0f) drawRoundRect(color, top, Size(x.coerceAtLeast(h), h), r)
                if (onChange != null) {
                    val knob = 8.dp.toPx()
                    drawCircle(Palette.text, knob, Offset(x.coerceIn(knob, size.width - knob), size.height / 2))
                }
            },
    )
}

@Composable
fun Section(title: String, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Column(modifier.fillMaxWidth().padding(bottom = 20.dp)) {
        Text(title, style = Type.title, modifier = Modifier.padding(bottom = 6.dp))
        content()
    }
}

@Composable
fun EmptyState(icon: ImageVector, title: String, detail: String? = null, action: @Composable () -> Unit = {}) {
    Column(
        Modifier.fillMaxSize().padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterVertically),
    ) {
        Glyph(icon, size = 32.dp, tint = Palette.muted)
        Text(title, style = Type.strong)
        if (detail != null) {
            Text(
                detail,
                Modifier.widthIn(max = 360.dp),
                style = Type.small,
                color = Palette.muted,
                textAlign = TextAlign.Center,
            )
        }
        action()
    }
}

/** Shared by context menus and drop-downs. */
data class MenuItem(
    val label: String,
    val icon: ImageVector? = null,
    val shortcut: String? = null,
    val enabled: Boolean = true,
    val danger: Boolean = false,
    val onClick: () -> Unit,
)

@Composable
fun MenuCard(items: List<MenuItem?>, onDismiss: () -> Unit, modifier: Modifier = Modifier) {
    Column(
        modifier
            .width(232.dp)
            .glass(PanelShape, Palette.raised, 0.94f)
            .border(1.dp, Palette.line, PanelShape)
            .padding(5.dp),
    ) {
        items.forEach { item ->
            if (item == null) {
                Box(Modifier.fillMaxWidth().padding(vertical = 5.dp).height(1.dp).background(Palette.line))
            } else {
                val tint = when {
                    !item.enabled -> Palette.muted.copy(alpha = 0.5f)
                    item.danger -> Palette.danger
                    else -> Palette.text
                }
                Row(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(min = 34.dp)
                        .clip(ControlShape)
                        .clickable(enabled = item.enabled) { onDismiss(); item.onClick() }
                        .padding(horizontal = 9.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Box(Modifier.size(16.dp)) { if (item.icon != null) Glyph(item.icon, size = 16.dp, tint = tint) }
                    Text(item.label, Modifier.weight(1f), color = tint, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (item.shortcut != null) Text(item.shortcut, style = Type.small, color = Palette.muted)
                }
            }
        }
    }
}

data class ItemClick(val touch: Boolean, val toggle: Boolean, val range: Boolean)

/**
 * Desktop conventions for things such as files and icons.
 *
 * Mouse: click, double click to open, right click for the menu, drag at once.
 * Touch: tap to open, hold for the menu, hold and move to drag.
 *
 * With [single], one click of the mouse opens as well, and the second one of a double click is ignored.
 */
fun Modifier.itemInput(
    key: Any?,
    onClick: (ItemClick) -> Unit,
    onOpen: () -> Unit,
    onMenu: (Offset) -> Unit,
    onDrag: (() -> Unit)? = null,
    single: Boolean = false,
): Modifier = composed {
    val click by rememberUpdatedState(onClick)
    val open by rememberUpdatedState(onOpen)
    val menu by rememberUpdatedState(onMenu)
    val drag by rememberUpdatedState(onDrag)
    semantics { onClick { open(); true } }.pointerInput(key) {
        var lastClick: Long? = null
        awaitEachGesture {
            val down = awaitFirstDown()
            val slop = viewConfiguration.touchSlop
            if (down.type == PointerType.Mouse) {
                val event = currentEvent
                if (event.buttons.isSecondaryPressed) {
                    down.consume()
                    menu(down.position)
                    return@awaitEachGesture
                }
                val mods = event.keyboardModifiers
                while (true) {
                    val c = awaitPointerEvent().changes.find { it.id == down.id } ?: return@awaitEachGesture
                    if (c.changedToUp()) {
                        c.consume()
                        click(ItemClick(false, mods.isCtrlPressed || mods.isMetaPressed, mods.isShiftPressed))
                        val second = lastClick?.let { c.uptimeMillis - it < viewConfiguration.doubleTapTimeoutMillis } == true
                        lastClick = if (second) null else c.uptimeMillis
                        if (second != single) open()
                        return@awaitEachGesture
                    }
                    if ((c.position - down.position).getDistance() > slop) {
                        drag?.invoke()
                        return@awaitEachGesture
                    }
                }
            } else {
                val held = awaitLongPressOrCancellation(down.id)
                if (held == null) {
                    val up = currentEvent.changes.find { it.id == down.id }
                    if (up != null && up.changedToUp()) {
                        up.consume()
                        click(ItemClick(touch = true, toggle = false, range = false))
                    }
                    return@awaitEachGesture
                }
                held.consume()
                while (true) {
                    val c = awaitPointerEvent().changes.find { it.id == down.id } ?: return@awaitEachGesture
                    c.consume()
                    if (!c.pressed) {
                        menu(down.position)
                        return@awaitEachGesture
                    }
                    if (drag != null && (c.position - held.position).getDistance() > slop) {
                        drag?.invoke()
                        return@awaitEachGesture
                    }
                }
            }
        }
    }
}

/** Mouse feedback for elements that use [itemInput] instead of `clickable`. */
fun Modifier.hoverTint(): Modifier = composed {
    val source = remember { MutableInteractionSource() }
    hoverable(source).indication(source, LocalIndication.current)
}

/** Menu for empty areas: right click or hold. */
fun Modifier.backgroundMenu(onClick: () -> Unit = {}, onMenu: (Offset) -> Unit) = composed {
    val click by rememberUpdatedState(onClick)
    val menu by rememberUpdatedState(onMenu)
    pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown()
            if (currentEvent.buttons.isSecondaryPressed) {
                down.consume()
                menu(down.position)
            } else {
                click()
                if (down.type != PointerType.Mouse && awaitLongPressOrCancellation(down.id) != null) menu(down.position)
            }
        }
    }
}
