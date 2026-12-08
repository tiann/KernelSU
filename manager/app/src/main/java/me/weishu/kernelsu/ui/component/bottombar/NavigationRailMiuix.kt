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
private val LocalRailInsets = compositionLocalOf { WindowInsets(0) }

@Composable
internal fun miuixSafeInsets(): WindowInsets =
    WindowInsets.systemBars.union(WindowInsets.captionBar).union(WindowInsets.displayCutout)

@Composable
internal fun miuixPageHorizontalInsets(): WindowInsets =
    miuixSafeInsets().only(WindowInsetsSides.Horizontal).add(LocalRailInsets.current)

@Composable
internal fun Modifier.miuixPageTopBarInsets(): Modifier = windowInsetsPadding(miuixPageHorizontalInsets())
    .windowInsetsPadding(miuixSafeInsets().only(WindowInsetsSides.Top))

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
        object : WindowInsets {
            private fun width(density: Density): Int = with(density) {
                ((GlassNavigationRailDefaults.Margin + GlassNavigationRailDefaults.ExpandedWidth) * state.progress).roundToPx()
            }

            override fun getLeft(density: Density, layoutDirection: LayoutDirection) =
                if (layoutDirection == LayoutDirection.Ltr) width(density) else 0

            override fun getRight(density: Density, layoutDirection: LayoutDirection) =
                if (layoutDirection == LayoutDirection.Rtl) width(density) else 0

            override fun getTop(density: Density) = 0
            override fun getBottom(density: Density) = 0
        }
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
        GlassNavigationRail(
            items = BottomBarDestination.entries.mapIndexed { index, destination ->
                GlassNavigationItem(
                    icon = destination.icon,
                    label = stringResource(destination.label),
                    badge = rememberNavigationBadge(index, navigationBadge),
                )
            },
            selectedIndex = mainState.selectedPage,
            onSelect = { mainState.animateToPage(it) },
            backdrop = backdrop,
            modifier = Modifier.windowInsetsPadding(miuixSafeInsets()),
            defaultWindowInsetsPadding = false,
            state = state,
            expandContentDescription = stringResource(R.string.nav_rail_expand),
            collapseContentDescription = stringResource(R.string.nav_rail_collapse),
        )
    }
}
