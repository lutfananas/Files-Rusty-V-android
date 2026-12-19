package com.rustyfiles.android.ui.components

import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import com.kyant.backdrop.backdrops.layerBackdrop
import com.kyant.backdrop.backdrops.rememberCombinedBackdrop
import com.kyant.backdrop.backdrops.rememberLayerBackdrop
import com.kyant.backdrop.drawBackdrop
import com.kyant.backdrop.effects.blur
import com.kyant.backdrop.effects.lens
import com.kyant.backdrop.effects.vibrancy
import com.kyant.backdrop.highlight.Highlight
import com.kyant.backdrop.shadow.Shadow
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Cancel
import androidx.compose.material.icons.rounded.ChevronLeft
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.rustyfiles.android.ui.theme.Ios
import com.rustyfiles.android.ui.theme.IosType

/** iOS rows darken while pressed instead of showing a ripple. */
@Composable
fun Modifier.iosPress(onClick: () -> Unit, onLongClick: (() -> Unit)? = null, enabled: Boolean = true): Modifier {
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val haptic = LocalHapticFeedback.current
    val c = Ios.colors
    return this
        .background(if (pressed) c.fill else Color.Transparent)
        .combinedClickable(
            interactionSource = source,
            indication = null,
            enabled = enabled,
            onClick = onClick,
            onLongClick = onLongClick?.let { { haptic.performHapticFeedback(HapticFeedbackType.LongPress); it() } },
        )
}

/** Buttons and icons dim while pressed. */
@Composable
fun Modifier.iosTap(onClick: () -> Unit, enabled: Boolean = true): Modifier {
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val alpha by animateFloatAsState(if (!enabled) 0.35f else if (pressed) 0.35f else 1f, tween(if (pressed) 0 else 200), label = "tap")
    return this
        .clickable(interactionSource = source, indication = null, enabled = enabled, onClick = onClick)
        .alpha(alpha)
}


/** A navigation bar's text button ("Edit", "Done", "Select"): a glass capsule of its own, or part of the bar's glass group. */
@Composable
fun BarButton(text: String, bold: Boolean = false, enabled: Boolean = true, color: Color = Ios.colors.tint, onClick: () -> Unit) {
    val grouped = LocalGlassGroup.current
    Box(
        (if (grouped) Modifier else Modifier.glass(CircleShape)).heightIn(min = 40.dp).iosTap(onClick, enabled).padding(horizontal = 14.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text,
            style = IosType.body.copy(fontWeight = if (bold) FontWeight.SemiBold else FontWeight.Medium),
            color = if (enabled) color else Ios.colors.tertiaryLabel,
            modifier = Modifier.padding(vertical = 9.dp),
        )
    }
}

@Composable
fun BarIcon(icon: ImageVector, description: String, enabled: Boolean = true, tint: Color = Ios.colors.label, onClick: () -> Unit) {
    val grouped = LocalGlassGroup.current
    Box((if (grouped) Modifier else Modifier.glass(CircleShape)).size(40.dp).iosTap(onClick, enabled), contentAlignment = Alignment.Center) {
        Icon(icon, description, tint = if (enabled) tint else Ios.colors.tertiaryLabel, modifier = Modifier.size(22.dp))
    }
}

/** iOS 26 back: a chevron in a glass circle (the parent's name is read out, not shown). */
@Composable
fun BackButton(label: String, onClick: () -> Unit) {
    val grouped = LocalGlassGroup.current
    Box((if (grouped) Modifier else Modifier.glass(CircleShape)).size(40.dp).iosTap(onClick), contentAlignment = Alignment.Center) {
        Icon(Icons.Rounded.ChevronLeft, "Back to $label", tint = Ios.colors.label, modifier = Modifier.size(30.dp))
    }
}

/**
 * The top bar of a page, iOS 26 style: no bar of its own, its buttons float in glass capsules (leading and trailing, each one
 * group). The small centered title fades in once the large title has scrolled away (`collapsed`).
 */
@Composable
fun NavBar(
    title: String,
    collapsed: Boolean,
    leading: @Composable RowScope.() -> Unit = {},
    trailing: @Composable RowScope.() -> Unit = {},
) {
    val c = Ios.colors
    val titleAlpha by animateFloatAsState(if (collapsed) 1f else 0f, tween(180), label = "title")
    Column(Modifier.fillMaxWidth().background(c.background).windowInsetsPadding(WindowInsets.statusBars)) {
        Box(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 12.dp)) {
            CompositionLocalProvider(LocalGlassGroup provides true) {
                Row(Modifier.align(Alignment.CenterStart).glass(CircleShape), verticalAlignment = Alignment.CenterVertically, content = leading)
            }
            Text(
                title,
                style = IosType.headline,
                color = c.label,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                textAlign = TextAlign.Center,
                modifier = Modifier.align(Alignment.Center).padding(horizontal = 104.dp).alpha(titleAlpha),
            )
            CompositionLocalProvider(LocalGlassGroup provides true) {
                Row(Modifier.align(Alignment.CenterEnd).glass(CircleShape), verticalAlignment = Alignment.CenterVertically, content = trailing)
            }
        }
    }
}


@Composable
fun LargeTitle(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        style = IosType.largeTitle,
        color = Ios.colors.label,
        maxLines = 2,
        overflow = TextOverflow.Ellipsis,
        modifier = modifier.padding(start = 16.dp, end = 16.dp, top = 2.dp, bottom = 8.dp),
    )
}

/** The search field of iOS 26: a glass capsule. */
@Composable
fun SearchField(value: String, onChange: (String) -> Unit, placeholder: String = "Search", modifier: Modifier = Modifier, onSubmit: () -> Unit = {}) {
    val c = Ios.colors
    Row(
        modifier.fillMaxWidth().height(42.dp).glass(CircleShape).padding(horizontal = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Rounded.Search, null, tint = c.secondaryLabel, modifier = Modifier.size(20.dp))
        Spacer(Modifier.width(6.dp))
        Box(Modifier.weight(1f)) {
            if (value.isEmpty()) Text(placeholder, style = IosType.body, color = c.secondaryLabel, maxLines = 1)
            BasicTextField(
                value = value,
                onValueChange = onChange,
                singleLine = true,
                textStyle = IosType.body.copy(color = c.label),
                cursorBrush = SolidColor(c.tint),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { onSubmit() }),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        if (value.isNotEmpty()) {
            Icon(Icons.Rounded.Cancel, "Clear", tint = c.tertiaryLabel, modifier = Modifier.size(18.dp).iosTap({ onChange("") }))
        }
    }
}

/** A grouped, inset section: optional header and footer around rounded rows. */
@Composable
fun Section(
    header: String? = null,
    footer: String? = null,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val c = Ios.colors
    Column(modifier.fillMaxWidth().padding(horizontal = 16.dp)) {
        if (header != null) {
            Text(header, style = IosType.subhead.copy(fontWeight = FontWeight.SemiBold), color = c.secondaryLabel, modifier = Modifier.padding(start = 20.dp, bottom = 6.dp, top = 8.dp))
        }
        Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(26.dp)).background(c.card)) { content() }
        if (footer != null) {
            Text(footer, style = IosType.footnote, color = c.secondaryLabel, modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 6.dp))
        }
        Spacer(Modifier.height(20.dp))
    }
}

/** A colored rounded-square icon, as in iOS Settings. */
@Composable
fun SettingsIcon(icon: ImageVector, color: Color) {
    Box(Modifier.size(29.dp).clip(RoundedCornerShape(7.dp)).background(color), contentAlignment = Alignment.Center) {
        Icon(icon, null, tint = Color.White, modifier = Modifier.size(19.dp))
    }
}

/** One row of a [Section]. `divider`: draw the hairline under it (off for the last row). */
@Composable
fun Cell(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    value: String? = null,
    icon: (@Composable () -> Unit)? = null,
    titleColor: Color = Ios.colors.label,
    chevron: Boolean = false,
    divider: Boolean = true,
    onClick: (() -> Unit)? = null,
    trailing: (@Composable () -> Unit)? = null,
) {
    val c = Ios.colors
    Column(if (onClick != null) modifier.iosPress(onClick) else modifier) {
        Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).padding(start = 16.dp, end = 12.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            if (icon != null) {
                icon()
                Spacer(Modifier.width(14.dp))
            }
            Column(Modifier.weight(1f)) {
                Text(title, style = IosType.body, color = titleColor, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (subtitle != null) Text(subtitle, style = IosType.footnote, color = c.secondaryLabel, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            if (value != null) Text(value, style = IosType.body, color = c.secondaryLabel, maxLines = 1, modifier = Modifier.padding(start = 8.dp))
            trailing?.invoke()
            if (chevron) Icon(Icons.Rounded.ChevronRight, null, tint = c.tertiaryLabel, modifier = Modifier.size(22.dp).padding(start = 2.dp))
        }
        if (divider) HorizontalDivider(thickness = 0.5.dp, color = c.separator, modifier = Modifier.padding(start = if (icon != null) 59.dp else 16.dp))
    }
}

/** The iOS toggle: green track, white knob with a shadow, springy. */
@Composable
fun IosSwitch(checked: Boolean, onChange: (Boolean) -> Unit, enabled: Boolean = true) {
    val c = Ios.colors
    val haptic = LocalHapticFeedback.current
    val x by animateDpAsState(if (checked) 20.dp else 0.dp, spring(dampingRatio = 0.7f, stiffness = Spring.StiffnessMediumLow), label = "knob")
    val track by androidx.compose.animation.animateColorAsState(if (checked) c.green else c.fill, tween(200), label = "track")
    Box(
        Modifier.size(51.dp, 31.dp).clip(CircleShape).background(track)
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, enabled = enabled) {
                haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                onChange(!checked)
            }
            .padding(2.dp),
    ) {
        Box(Modifier.offset(x = x).size(27.dp).shadow(3.dp, CircleShape).glass(CircleShape, tint = Color.White))
    }
}

/** The segmented control of iOS 26: a capsule track with a glass thumb that slides. */
@Composable
fun Segmented(options: List<String>, selected: Int, onSelect: (Int) -> Unit, modifier: Modifier = Modifier) {
    val c = Ios.colors
    BoxWithConstraints(modifier.fillMaxWidth().height(36.dp).clip(CircleShape).background(c.fill).padding(3.dp)) {
        val w = maxWidth / options.size
        val x by animateDpAsState(w * selected, spring(dampingRatio = 0.78f, stiffness = Spring.StiffnessMediumLow), label = "seg")
        Box(
            Modifier.offset(x = x).width(w).fillMaxHeight()
                .shadow(3.dp, CircleShape, ambientColor = Color.Black.copy(alpha = 0.2f), spotColor = Color.Black.copy(alpha = 0.2f))
                .glass(CircleShape, tint = if (c.dark) Color(0xFF636366) else Color.White),
        )
        Row(Modifier.fillMaxSize()) {
            options.forEachIndexed { i, o ->
                Box(
                    Modifier.weight(1f).fillMaxHeight().clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { onSelect(i) },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(o, style = IosType.footnote.copy(fontWeight = if (i == selected) FontWeight.SemiBold else FontWeight.Medium), color = c.label, maxLines = 1)
                }
            }
        }
    }
}


data class TabItem(val key: String, val label: String, val icon: ImageVector, val badge: Int = 0)

/** Room the floating tab bar takes at the bottom of the screen (without the system navigation bar). */
val TabBarSpace = 86.dp

/**
 * The iOS 26 tab bar: a capsule of liquid glass floating over the content, which scrolls on beneath it. The selected tab sits in a
 * lighter pill that slides between tabs.
 */
/**
 * The iOS 26 tab bar: a floating glass capsule whose selection is a drop of liquid glass. The drop follows the pages
 * as they are swiped ([position] is the pager's page plus its offset), can be dragged along the bar itself, and while
 * it moves it lifts and swells into a convex lens that magnifies the icons under it.
 */
@Composable
fun TabBar(items: List<TabItem>, selected: String, onSelect: (String) -> Unit, modifier: Modifier = Modifier, position: Float? = null) {
    val c = Ios.colors
    val index = items.indexOfFirst { it.key == selected }.coerceAtLeast(0)
    val outer = LocalBackdrop.current
    val real = outer != null && GlassConfig.realGlass
    val icons = rememberLayerBackdrop()
    var dragging by remember { mutableStateOf(false) }
    var dragX by remember { mutableFloatStateOf(0f) }
    val settled by animateFloatAsState(index.toFloat(), spring(dampingRatio = 0.72f, stiffness = 420f), label = "tab")
    Box(
        modifier.windowInsetsPadding(WindowInsets.navigationBars).padding(start = 20.dp, end = 20.dp, bottom = 10.dp)
            .widthIn(max = 520.dp).fillMaxWidth().height(64.dp).liquidGlass(CircleShape),
    ) {
        BoxWithConstraints(
            Modifier.fillMaxSize().padding(4.dp).pointerInput(items.size) {
                val w = size.width / items.size.toFloat()
                detectHorizontalDragGestures(
                    onDragStart = { o -> dragging = true; dragX = o.x },
                    onDragEnd = {
                        dragging = false
                        onSelect(items[(dragX / w).toInt().coerceIn(0, items.lastIndex)].key)
                    },
                    onDragCancel = { dragging = false },
                ) { change, amount ->
                    change.consume()
                    dragX = (dragX + amount).coerceIn(0f, size.width.toFloat())
                }
            },
        ) {
            val w = maxWidth / items.size
            val wPx = constraints.maxWidth / items.size.toFloat()
            val pos = when {
                dragging -> (dragX / wPx - 0.5f).coerceIn(0f, items.lastIndex.toFloat())
                position != null -> position.coerceIn(0f, items.lastIndex.toFloat())
                else -> settled
            }
            val moving = dragging || (position != null && kotlin.math.abs(position - kotlin.math.round(position)) > 0.02f)
            val lift by animateFloatAsState(if (moving) 1f else 0f, spring(dampingRatio = 0.6f, stiffness = 380f), label = "lift")
            val near = kotlin.math.round(pos).toInt()
            Row(Modifier.fillMaxSize().then(if (real) Modifier.layerBackdrop(icons) else Modifier)) {
                items.forEachIndexed { i, t ->
                    val sel = i == near
                    Column(
                        Modifier.weight(1f).fillMaxHeight().clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { onSelect(t.key) },
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.Center,
                    ) {
                        Box {
                            Icon(t.icon, t.label, tint = if (sel) c.tint else c.label, modifier = Modifier.size(25.dp))
                            if (t.badge > 0) {
                                Box(Modifier.align(Alignment.TopEnd).offset(x = 8.dp, y = (-4).dp).size(18.dp).clip(CircleShape).background(c.red), contentAlignment = Alignment.Center) {
                                    Text("${t.badge}", style = IosType.caption2.copy(fontWeight = FontWeight.Bold), color = Color.White)
                                }
                            }
                        }
                        Text(t.label, style = IosType.caption2.copy(fontWeight = FontWeight.SemiBold), color = if (sel) c.tint else c.label)
                    }
                }
            }
            val drop = Modifier.offset(x = w * pos).width(w).fillMaxHeight()
            // at rest: a quiet capsule behind a sharp icon
            Box(drop.graphicsLayer { alpha = 1f - lift }.clip(CircleShape).background(if (c.dark) Color.White.copy(alpha = 0.14f) else Color.Black.copy(alpha = 0.07f)))
            // moving: the capsule lifts into a convex drop of glass that bends and magnifies what's under it
            if (real) {
                val both = rememberCombinedBackdrop(outer!!, icons)
                val dark = c.dark
                Box(
                    drop.graphicsLayer {
                        // pops out of the capsule and swells a little past it
                        val s = 1.16f * lift
                        scaleX = s
                        scaleY = s
                    }.drawBackdrop(
                        backdrop = both,
                        shape = { CircleShape },
                        effects = {
                            vibrancy()
                            lens((8f + 6f * lift).dp.toPx(), (8f + 14f * lift).dp.toPx(), depthEffect = true, chromaticAberration = true)
                        },
                        highlight = { Highlight.Default.copy(alpha = if (dark) 0.7f else 1f) },
                        shadow = { Shadow(radius = 16.dp, color = Color.Black.copy(alpha = if (dark) 0.35f else 0.14f)) },
                        onDrawSurface = { drawRect(if (dark) Color.White.copy(alpha = 0.08f) else Color.White.copy(alpha = 0.12f)) },
                    ),
                )
            }
        }
    }
}

data class SheetAction(val label: String, val icon: ImageVector? = null, val destructive: Boolean = false, val onClick: () -> Unit)

/** The iOS action sheet: a floating rounded group of actions over a separate Cancel. */
@Composable
fun ActionSheet(visible: Boolean, title: String?, message: String? = null, actions: List<SheetAction>, onDismiss: () -> Unit) {
    if (!visible) return
    val c = Ios.colors
    var shown by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { shown = true }
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        val fill = c.dialogFill(dialogGlass())
        Box(Modifier.fillMaxSize().clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { onDismiss() }, contentAlignment = Alignment.BottomCenter) {
            AnimatedVisibility(shown, enter = slideInVertically(spring(dampingRatio = 0.86f, stiffness = 500f)) { it } + fadeIn(), exit = slideOutVertically { it } + fadeOut()) {
                Column(Modifier.widthIn(max = 520.dp).fillMaxWidth().windowInsetsPadding(WindowInsets.navigationBars).padding(10.dp)) {
                    Column(Modifier.fillMaxWidth().glass(RoundedCornerShape(30.dp), tint = fill, elevated = true).clip(RoundedCornerShape(30.dp))) {
                        if (title != null || message != null) {
                            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                                if (title != null) Text(title, style = IosType.footnote.copy(fontWeight = FontWeight.SemiBold), color = c.secondaryLabel, textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                if (message != null) Text(message, style = IosType.footnote, color = c.secondaryLabel, textAlign = TextAlign.Center)
                            }
                            HorizontalDivider(thickness = 0.5.dp, color = c.separator)
                        }
                        actions.forEachIndexed { i, a ->
                            Row(
                                Modifier.fillMaxWidth().height(56.dp).iosPress({ onDismiss(); a.onClick() }).padding(horizontal = 20.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.Center,
                            ) {
                                Text(a.label, style = IosType.title3.copy(fontWeight = FontWeight.Normal), color = if (a.destructive) c.red else c.tint, modifier = Modifier.weight(1f), textAlign = if (a.icon != null) TextAlign.Start else TextAlign.Center)
                                if (a.icon != null) Icon(a.icon, null, tint = if (a.destructive) c.red else c.tint, modifier = Modifier.size(22.dp))
                            }
                            if (i < actions.lastIndex) HorizontalDivider(thickness = 0.5.dp, color = c.separator)
                        }
                    }
                    Spacer(Modifier.height(8.dp))
                    Box(Modifier.fillMaxWidth().height(58.dp).glass(CircleShape, tint = fill, elevated = true).clip(CircleShape).iosPress(onDismiss), contentAlignment = Alignment.Center) {
                        Text("Cancel", style = IosType.title3, color = c.tint)
                    }
                }
            }
        }
    }
}

data class AlertButton(val label: String, val bold: Boolean = false, val destructive: Boolean = false, val onClick: () -> Unit)

/** The iOS alert: centered, title and message, an optional text field, buttons divided by hairlines. */
@Composable
fun IosAlert(
    title: String,
    message: String? = null,
    field: String? = null,
    onFieldChange: (String) -> Unit = {},
    fieldPlaceholder: String = "",
    password: Boolean = false,
    buttons: List<AlertButton>,
    onDismiss: () -> Unit,
) {
    val c = Ios.colors
    val focus = remember { FocusRequester() }
    Dialog(onDismissRequest = onDismiss) {
        val fill = c.dialogFill(dialogGlass())
        Column(Modifier.width(300.dp).glass(RoundedCornerShape(34.dp), tint = fill, elevated = true).padding(bottom = 14.dp)) {
            Column(Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 22.dp, bottom = 16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(title, style = IosType.headline, color = c.label, textAlign = TextAlign.Center)
                if (message != null) {
                    Spacer(Modifier.height(4.dp))
                    Text(message, style = IosType.footnote, color = c.label, textAlign = TextAlign.Center)
                }
                if (field != null) {
                    Spacer(Modifier.height(14.dp))
                    Box(Modifier.fillMaxWidth().clip(CircleShape).background(c.fill).padding(horizontal = 14.dp, vertical = 10.dp)) {
                        if (field.isEmpty()) Text(fieldPlaceholder, style = IosType.subhead, color = c.tertiaryLabel)
                        BasicTextField(
                            value = field,
                            onValueChange = onFieldChange,
                            singleLine = true,
                            textStyle = IosType.subhead.copy(color = c.label),
                            cursorBrush = SolidColor(c.tint),
                            visualTransformation = if (password) PasswordVisualTransformation() else VisualTransformation.None,
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                            keyboardActions = KeyboardActions(onDone = { buttons.lastOrNull()?.let { onDismiss(); it.onClick() } }),
                            modifier = Modifier.fillMaxWidth().focusRequester(focus),
                        )
                    }
                    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
                }
            }
            if (buttons.size == 2) {
                Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    buttons.forEach { b -> AlertButtonView(b, Modifier.weight(1f), onDismiss) }
                }
            } else {
                Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    buttons.forEach { b -> AlertButtonView(b, Modifier.fillMaxWidth(), onDismiss) }
                }
            }
        }
    }
}

@Composable
private fun AlertButtonView(b: AlertButton, modifier: Modifier, onDismiss: () -> Unit) {
    val c = Ios.colors
    // iOS 26: capsules; the preferred action is the tinted one
    val prominent = b.bold && !b.destructive
    Box(
        modifier.height(48.dp).glass(CircleShape, tint = if (prominent) c.tint else c.fill).clip(CircleShape).iosPress({ onDismiss(); b.onClick() }),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            b.label, style = IosType.body.copy(fontWeight = if (b.bold) FontWeight.SemiBold else FontWeight.Medium),
            color = when { prominent -> Color.White; b.destructive -> c.red; else -> c.label }, maxLines = 1,
        )
    }
}

/** A glass capsule button: tinted ("glass prominent") or clear, as iOS 26 uses for actions. */
@Composable
fun PillButton(text: String, modifier: Modifier = Modifier, icon: ImageVector? = null, filled: Boolean = true, color: Color = Ios.colors.tint, enabled: Boolean = true, onClick: () -> Unit) {
    Row(
        modifier.height(52.dp).glass(CircleShape, tint = if (filled) color else color.copy(alpha = 0.14f)).clip(CircleShape).iosTap(onClick, enabled).padding(horizontal = 22.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
    ) {
        if (icon != null) {
            Icon(icon, null, tint = if (filled) Color.White else color, modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
        }
        Text(text, style = IosType.headline, color = if (filled) Color.White else color)
    }
}

/** A banner that slides down from the top (notices, errors). */
@Composable
fun Banner(text: String?, isError: Boolean, action: String? = null, onAction: () -> Unit = {}) {
    val c = Ios.colors
    AnimatedVisibility(text != null, enter = slideInVertically { -it } + fadeIn(), exit = slideOutVertically { -it } + fadeOut()) {
        Row(
            Modifier.windowInsetsPadding(WindowInsets.statusBars).padding(horizontal = 12.dp, vertical = 6.dp).fillMaxWidth()
                .liquidGlass(RoundedCornerShape(26.dp), tint = c.dialogFill(true)).padding(horizontal = 18.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.size(8.dp).clip(CircleShape).background(if (isError) c.red else c.green))
            Spacer(Modifier.width(10.dp))
            Text(text ?: "", style = IosType.subhead, color = c.label, modifier = Modifier.weight(1f), maxLines = 3, overflow = TextOverflow.Ellipsis)
            if (action != null) Text(action, style = IosType.subhead.copy(fontWeight = FontWeight.SemiBold), color = c.tint, modifier = Modifier.padding(start = 10.dp).iosTap(onAction))
        }
    }
}

val PagePadding = PaddingValues(bottom = 24.dp)
