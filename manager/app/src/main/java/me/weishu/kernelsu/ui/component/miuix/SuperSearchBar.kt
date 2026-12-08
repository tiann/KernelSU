package me.weishu.kernelsu.ui.component.miuix

import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import me.weishu.kernelsu.ui.component.SearchStatus
import me.weishu.kernelsu.ui.component.bottombar.miuixPageHorizontalInsets
import me.weishu.kernelsu.ui.component.bottombar.miuixSafeInsets
import top.yukonga.miuix.kmp.basic.Icon
import top.yukonga.miuix.kmp.glass.GlassIconButton
import top.yukonga.miuix.kmp.glass.GlassSearchOverlayDefaults
import top.yukonga.miuix.kmp.glass.rememberGlassSearchBarAlpha
import top.yukonga.miuix.kmp.icon.MiuixIcons
import top.yukonga.miuix.kmp.icon.symbol.Search
import top.yukonga.miuix.kmp.symbol.toImageVector
import top.yukonga.miuix.kmp.utils.overScrollVertical

/** Like `padding(top = …)` but reads [top] in the layout phase, so a frame-rate value relayouts instead of recomposing. */
internal fun Modifier.deferredTopPadding(top: () -> Dp): Modifier = layout { measurable, constraints ->
    val topPx = top().roundToPx().coerceAtLeast(0)
    val placeable = measurable.measure(
        Constraints(
            minWidth = constraints.minWidth,
            maxWidth = constraints.maxWidth,
            minHeight = (constraints.minHeight - topPx).coerceAtLeast(0),
            maxHeight = if (constraints.maxHeight == Constraints.Infinity) {
                Constraints.Infinity
            } else {
                (constraints.maxHeight - topPx).coerceAtLeast(0)
            }
        )
    )
    val width = constraints.constrainWidth(placeable.width)
    val height = constraints.constrainHeight(placeable.height + topPx)
    layout(width, height) {
        placeable.place(0, topPx)
    }
}

private val LocalSearchRouteActive = compositionLocalOf { true }
internal val LocalSearchTopPadding = compositionLocalOf<() -> Dp> { { 0.dp } }

@Composable
internal fun GlassSearchRoute(active: Boolean, content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalSearchRouteActive provides active) {
        // Stay above this route's chrome, but inside its navigation transform.
        GlassSearchHost(content)
    }
}

@Composable
internal fun SearchStatus.searchPageModifier(): Modifier {
    val expanded = shouldExpand()
    val alpha = rememberGlassSearchBarAlpha(expanded)
    return Modifier.graphicsLayer { this.alpha = alpha.value }
        .then(
            if (expanded) Modifier
                .focusProperties { onEnter = { cancelFocusChange() } }
                .focusGroup()
                .clearAndSetSemantics {}
            else Modifier
        )
}

@Composable
internal fun GlassSearchButton(label: String, onClick: () -> Unit) {
    GlassIconButton(onClick = onClick) {
        Icon(
            imageVector = MiuixIcons.Symbol.Search.toImageVector(),
            contentDescription = label.ifBlank { stringResource(android.R.string.search_go) },
            modifier = Modifier.size(28.dp),
        )
    }
}

@Composable
internal fun SearchStatus.SearchPager(
    onSearchStatusChange: (SearchStatus) -> Unit,
    defaultResult: @Composable (LazyListState, PaddingValues) -> Unit = { _, _ -> },
    result: @Composable (LazyListState, PaddingValues) -> Unit,
) {
    val routeActive = LocalSearchRouteActive.current
    val listState = rememberLazyListState()
    val focusRequester = remember { FocusRequester() }
    // Keep this with the pager entry so navigating away and back doesn't restart the IME.
    var initialFocusRequested by rememberSaveable(shouldExpand()) { mutableStateOf(false) }
    var resetAfterExit by remember { mutableStateOf(false) }

    GlassSearchLayer {
        val status = this@SearchPager
        val railPadding = LocalSearchTopPadding.current
        val interactive = status.shouldExpand() && routeActive
        LaunchedEffect(interactive) {
            if (interactive && !initialFocusRequested) {
                initialFocusRequested = focusRequester.requestFocus()
            }
        }
        val overscroll = remember { mutableFloatStateOf(0f) }
        val reportOverscroll: (Float) -> Unit = remember { { overscroll.floatValue = it } }
        val safeInsets = miuixSafeInsets()
        val horizontalInsets = Modifier.windowInsetsPadding(miuixPageHorizontalInsets())
        val safePadding = safeInsets.asPaddingValues()
        val searchPadding = remember(safePadding, railPadding) {
            object : PaddingValues {
                override fun calculateLeftPadding(layoutDirection: LayoutDirection) = 0.dp
                override fun calculateRightPadding(layoutDirection: LayoutDirection) = 0.dp
                override fun calculateTopPadding() = safePadding.calculateTopPadding() + railPadding() +
                    GlassSearchOverlayDefaults.BarHeight + GlassSearchOverlayDefaults.VerticalPadding * 2
                override fun calculateBottomPadding() = 0.dp
            }
        }
        GlassScreenSearch(
            expanded = status.shouldExpand(),
            routeActive = routeActive,
            query = status.searchText,
            onQueryChange = {
                listState.requestScrollToItem(0)
                onSearchStatusChange(status.copy(searchText = it))
            },
            onDismiss = {
                resetAfterExit = true
                onSearchStatusChange(status.copy(current = SearchStatus.Status.COLLAPSED))
            },
            onExitFinished = {
                if (resetAfterExit) {
                    resetAfterExit = false
                    listState.requestScrollToItem(0)
                    if (status.searchText.isNotEmpty()) {
                        onSearchStatusChange(status.copy(searchText = ""))
                    }
                }
            },
            label = status.label.ifBlank { stringResource(android.R.string.search_go) },
            topInsets = safeInsets.only(WindowInsetsSides.Top),
            // This layer covers the app chrome; only window obstructions displace results.
            bottomInsets = safeInsets.union(WindowInsets.ime).only(WindowInsetsSides.Bottom),
            horizontalInsets = horizontalInsets,
            searchPadding = searchPadding,
            searchTopPadding = railPadding,
            focusRequester = focusRequester,
            scrollOffset = {
                when {
                    listState.layoutInfo.totalItemsCount == 0 -> 0f
                    listState.firstVisibleItemIndex > 0 -> Float.MAX_VALUE
                    else -> (listState.firstVisibleItemScrollOffset - overscroll.floatValue).coerceAtLeast(0f)
                }
            },
            modifier = Modifier.zIndex(5f),
        ) {
            Box(Modifier.fillMaxSize().then(horizontalInsets).overScrollVertical(onOffsetChanged = reportOverscroll)) {
                when (status.resultStatus) {
                    SearchStatus.ResultStatus.DEFAULT -> defaultResult(listState, searchPadding)
                    SearchStatus.ResultStatus.EMPTY, SearchStatus.ResultStatus.LOAD -> Unit
                    SearchStatus.ResultStatus.SHOW -> result(listState, searchPadding)
                }
            }
        }
    }
}
