package me.weishu.kernelsu.ui.component.miuix

import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import me.weishu.kernelsu.ui.util.LocalPageBackdrop
import top.yukonga.miuix.kmp.basic.Icon
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.glass.GlassIconButton
import top.yukonga.miuix.kmp.glass.GlassPopupDefaults
import top.yukonga.miuix.kmp.glass.GlassTopAppBarDefaults
import top.yukonga.miuix.kmp.glass.GlassTransformPopup
import top.yukonga.miuix.kmp.glass.glassPopupAnchor
import top.yukonga.miuix.kmp.glass.glassPopupAnchorContent
import top.yukonga.miuix.kmp.glass.rememberGlassPopupAnchor
import top.yukonga.miuix.kmp.icon.MiuixIcons
import top.yukonga.miuix.kmp.icon.symbol.Ok
import top.yukonga.miuix.kmp.squircle.squircleClip
import top.yukonga.miuix.kmp.symbol.SymbolWeights
import top.yukonga.miuix.kmp.symbol.toImageVector
import top.yukonga.miuix.kmp.theme.MiuixTheme
import top.yukonga.miuix.kmp.utils.MiuixIndication

private val LocalGlassMenus = staticCompositionLocalOf<GlassMenuHostState?> { null }
private val LocalGlassSearchLayers = staticCompositionLocalOf<MutableList<@Composable BoxScope.() -> Unit>?> { null }

private class GlassMenuEntry(val menu: GlassMenuState, val content: @Composable BoxScope.() -> Unit)

private class GlassMenuHostState {
    val entries = mutableStateListOf<GlassMenuEntry>()
    var latest by mutableStateOf<GlassMenuState?>(null)
        private set

    fun open(menu: GlassMenuState) {
        if (latest === menu) return
        latest?.dismiss()
        latest = menu
    }

    fun remove(entry: GlassMenuEntry) {
        entries.remove(entry)
        if (latest === entry.menu) latest = null
    }
}

internal class GlassMenuState(private val onOpen: (GlassMenuState) -> Unit) {
    var isOpen by mutableStateOf(false)
        private set

    fun open() {
        onOpen(this)
        isOpen = true
    }

    fun dismiss() {
        isOpen = false
    }
}

@Composable
internal fun rememberGlassMenuState(): GlassMenuState {
    val host = LocalGlassMenus.current
    return remember(host) { GlassMenuState { host?.open(it) } }
}

@Composable
internal fun GlassMenuHost(content: @Composable () -> Unit) {
    val host = remember { GlassMenuHostState() }
    Box(Modifier.fillMaxSize()) {
        CompositionLocalProvider(LocalGlassMenus provides host, content = content)
        host.entries.forEach { entry ->
            key(entry) {
                Box(
                    modifier = Modifier
                        .zIndex(if (host.latest === entry.menu) 1f else 0f)
                        .focusProperties { if (!entry.menu.isOpen) canFocus = false },
                    content = entry.content,
                )
            }
        }
    }
}

@Composable
internal fun GlassSearchHost(content: @Composable () -> Unit) {
    val layers = remember { mutableStateListOf<@Composable BoxScope.() -> Unit>() }
    Box(Modifier.fillMaxSize()) {
        CompositionLocalProvider(LocalGlassSearchLayers provides layers, content = content)
        layers.forEach { layer -> key(layer) { layer() } }
    }
}

@Composable
internal fun GlassMenuLayer(menu: GlassMenuState, content: @Composable BoxScope.() -> Unit) {
    val host = LocalGlassMenus.current
    if (host == null) {
        Box(Modifier.focusProperties { if (!menu.isOpen) canFocus = false }, content = content)
        return
    }
    val currentContent by rememberUpdatedState(content)
    val entry = remember(menu) { GlassMenuEntry(menu) { currentContent() } }
    DisposableEffect(host, entry) {
        host.entries.add(entry)
        onDispose { host.remove(entry) }
    }
}

@Composable
internal fun GlassSearchLayer(content: @Composable BoxScope.() -> Unit) {
    val layers = LocalGlassSearchLayers.current
    if (layers == null) {
        Box(content = content)
        return
    }
    val currentContent by rememberUpdatedState(content)
    val entry: @Composable BoxScope.() -> Unit = remember { { currentContent() } }
    DisposableEffect(layers, entry) {
        layers.add(entry)
        onDispose { layers.remove(entry) }
    }
}

@Composable
internal fun GlassMenuButton(
    icon: ImageVector,
    contentDescription: String,
    modifier: Modifier = Modifier,
    tint: Color = MiuixTheme.colorScheme.onSurface,
    content: @Composable ColumnScope.(dismiss: () -> Unit) -> Unit,
) {
    val anchor = rememberGlassPopupAnchor()
    val menu = rememberGlassMenuState()
    val dismiss = remember(menu) { menu::dismiss }
    val backdrop = LocalPageBackdrop.current
    GlassMenuLayer(menu) {
        GlassTransformPopup(
            show = menu.isOpen,
            onDismissRequest = dismiss,
            anchor = anchor,
            backdrop = backdrop,
            anchorContent = { Icon(icon, null, Modifier.size(28.dp), tint = tint) },
        ) { content(dismiss) }
    }
    GlassIconButton(
        onClick = { if (menu.isOpen) menu.dismiss() else menu.open() },
        modifier = modifier.glassPopupAnchor(anchor, GlassTopAppBarDefaults.ButtonSize / 2, floating = true),
    ) {
        Icon(icon, contentDescription, Modifier.size(28.dp).glassPopupAnchorContent(anchor), tint = tint)
    }
}

@Composable
internal fun GlassMenuItem(text: String, selected: Boolean? = null, onClick: () -> Unit) {
    val color = if (selected == true) MiuixTheme.colorScheme.primary else MiuixTheme.colorScheme.onSurfaceContainer
    val pressedColor = GlassPopupDefaults.itemPressedColor()
    val interaction = remember { MutableInteractionSource() }
    val indication = remember(pressedColor) {
        MiuixIndication(color = pressedColor.copy(alpha = 1f), pressAlpha = pressedColor.alpha)
    }
    val action = if (selected == null) {
        Modifier.clickable(
            interactionSource = interaction,
            indication = indication,
            role = Role.Button,
            onClick = onClick,
        )
    } else {
        Modifier.selectable(
            selected = selected,
            interactionSource = interaction,
            indication = indication,
            role = Role.RadioButton,
            onClick = onClick,
        )
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = GlassPopupDefaults.ItemMinHeight)
            .padding(horizontal = GlassPopupDefaults.ItemPressInset)
            .squircleClip(GlassPopupDefaults.ItemPressRadius)
            .then(action)
            .padding(
                horizontal = GlassPopupDefaults.ItemPaddingHorizontal - GlassPopupDefaults.ItemPressInset,
                vertical = GlassPopupDefaults.ItemPaddingVertical,
            ),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = text,
            modifier = Modifier.weight(1f),
            fontSize = MiuixTheme.textStyles.body1.fontSize,
            fontWeight = FontWeight.Medium,
            color = color,
        )
        if (selected != null) {
            Icon(
                imageVector = MiuixIcons.Symbol.Ok.toImageVector(weight = SymbolWeights.Max),
                contentDescription = null,
                modifier = Modifier
                    .padding(start = GlassPopupDefaults.ItemIconGap)
                    .size(GlassPopupDefaults.ItemTickSize),
                tint = if (selected) color else Color.Transparent,
            )
        }
    }
}
