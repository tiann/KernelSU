package me.weishu.kernelsu.ui.component.bottombar

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.add
import androidx.compose.foundation.layout.captionBar
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import me.weishu.kernelsu.Natives
import me.weishu.kernelsu.R
import me.weishu.kernelsu.data.repository.SettingsRepositoryImpl
import me.weishu.kernelsu.ui.LocalMainPagerState
import me.weishu.kernelsu.ui.component.miuix.GlassSearchHost
import me.weishu.kernelsu.ui.component.miuix.LocalSearchTopPadding
import me.weishu.kernelsu.ui.theme.LocalEnableBlur
import me.weishu.kernelsu.ui.util.rememberBlurBackdrop
import top.yukonga.miuix.kmp.blur.layerBackdrop
import top.yukonga.miuix.kmp.glass.GlassNavigationItem
import top.yukonga.miuix.kmp.glass.GlassNavigationRail
import top.yukonga.miuix.kmp.glass.GlassNavigationRailDefaults
import top.yukonga.miuix.kmp.glass.GlassNavigationRailState
import top.yukonga.miuix.kmp.glass.rememberGlassNavigationRailState

internal val LocalRailTitleAlpha = compositionLocalOf<() -> Float> { { 1f } }
internal val LocalRailCenterObstructionStart = compositionLocalOf<() -> Dp> { { Dp.Unspecified } }
private val LocalRailInsets = compositionLocalOf<RailInsets?> { null }

@Composable
internal fun miuixSafeInsets(): WindowInsets {
    val systemBars = WindowInsets.systemBars
    val captionBar = WindowInsets.captionBar
    val displayCutout = WindowInsets.displayCutout
    return remember(systemBars, captionBar, displayCutout) {
        systemBars.union(captionBar).union(displayCutout)
            .union(WindowInsets(top = GlassNavigationRailDefaults.MinTopInset))
    }
}

@Composable
internal fun miuixPageHorizontalInsets(): WindowInsets {
    val safeInsets = miuixSafeInsets().only(WindowInsetsSides.Horizontal)
    return LocalRailInsets.current?.let { safeInsets.add(it) } ?: safeInsets
}

@Composable
internal fun Modifier.miuixPageTopBarInsets(): Modifier = windowInsetsPadding(miuixPageHorizontalInsets())
    .windowInsetsPadding(miuixSafeInsets().only(WindowInsetsSides.Top))

@Composable
internal fun WithMiuixPageRailInsets(freeze: () -> Boolean, content: @Composable () -> Unit) {
    val railInsets = LocalRailInsets.current
    if (railInsets == null) {
        content()
        return
    }

    val pageInsets = remember(railInsets, freeze) { railInsets.freezeWhile(freeze) }
    CompositionLocalProvider(LocalRailInsets provides pageInsets, content = content)
}

private class RailInsets(private val start: () -> Dp) : WindowInsets {
    // Cached in dp so density and layout direction still apply to frozen pages.
    fun freezeWhile(freeze: () -> Boolean): RailInsets {
        var lastStart = Dp.Unspecified
        return RailInsets {
            if (freeze() && lastStart != Dp.Unspecified) lastStart else start().also { lastStart = it }
        }
    }

    override fun getLeft(density: Density, layoutDirection: LayoutDirection): Int =
        if (layoutDirection == LayoutDirection.Ltr) with(density) { start().roundToPx() } else 0

    override fun getRight(density: Density, layoutDirection: LayoutDirection): Int =
        if (layoutDirection == LayoutDirection.Rtl) with(density) { start().roundToPx() } else 0

    override fun getTop(density: Density) = 0
    override fun getBottom(density: Density) = 0
}

@Composable
internal fun rememberMiuixNavigationRailState(): GlassNavigationRailState {
    val settingsRepo = remember { SettingsRepositoryImpl() }
    val state = rememberGlassNavigationRailState(initialExpanded = settingsRepo.navigationRailExpanded)
    LaunchedEffect(state.expanded) {
        settingsRepo.navigationRailExpanded = state.expanded
    }
    return state
}

@Composable
internal fun NavigationRailMiuix(
    navigationBadge: NavigationBadgeState,
    state: GlassNavigationRailState = rememberMiuixNavigationRailState(),
    content: @Composable () -> Unit,
) {
    val mainState = LocalMainPagerState.current
    val titleAlpha: () -> Float = remember(state) { { state.progress } }
    val centerObstructionStart: () -> Dp = remember(state) {
        { if (!state.expanded && state.collapsedWidth > 0.dp) state.collapsedStart else Dp.Unspecified }
    }
    val searchTopPadding = remember(state) {
        { (GlassNavigationRailDefaults.CollapsedTop + GlassNavigationRailDefaults.CollapsedHeight + 4.dp) * (1f - state.progress) }
    }
    val backdrop = rememberBlurBackdrop(LocalEnableBlur.current)
    val railInsets = remember(state) {
        RailInsets { (GlassNavigationRailDefaults.Margin + GlassNavigationRailDefaults.ExpandedWidth) * state.progress }
    }
    Box(Modifier.fillMaxSize()) {
        Box(Modifier.fillMaxSize().then(if (backdrop != null) Modifier.layerBackdrop(backdrop) else Modifier)) {
            CompositionLocalProvider(
                LocalRailTitleAlpha provides titleAlpha,
                LocalRailCenterObstructionStart provides centerObstructionStart,
                LocalRailInsets provides railInsets,
                LocalSearchTopPadding provides searchTopPadding,
            ) {
                GlassSearchHost(content)
            }
        }
        // Limited mode only exposes Home (page 0) and Settings (page 1 there).
        val destinations = if (Natives.isFullFeatured()) {
            BottomBarDestination.entries
        } else {
            listOf(BottomBarDestination.Home, BottomBarDestination.Setting)
        }
        GlassNavigationRail(
            items = destinations.map { destination ->
                GlassNavigationItem(
                    icon = destination.icon,
                    label = stringResource(destination.label),
                    badge = rememberNavigationBadge(destination.ordinal, navigationBadge),
                )
            },
            selectedIndex = mainState.selectedPage,
            onSelect = { mainState.animateToPage(it) },
            backdrop = backdrop,
            state = state,
            expandContentDescription = stringResource(R.string.nav_rail_expand),
            collapseContentDescription = stringResource(R.string.nav_rail_collapse),
        )
    }
}
