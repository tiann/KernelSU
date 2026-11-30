package me.weishu.kernelsu.ui.component.material

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.material3.LargeFlexibleTopAppBar
import androidx.compose.material3.TopAppBar as MaterialTopAppBar
import androidx.compose.material3.TopAppBarColors
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.TopAppBarScrollBehavior
import androidx.compose.material3.rememberTopAppBarState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import com.itos.coui.backdrop.CouiBackdrop
import com.itos.coui.layout.CouiPageDefaults
import com.itos.coui.topappbar.CouiCollapsingAppBarDefaults
import com.itos.coui.topappbar.CouiTopAppBarDefaults
import com.itos.coui.topappbar.CouiTopAppBarScrollBehavior
import com.itos.coui.topappbar.LargeTopAppBar
import com.itos.coui.topappbar.TopAppBar as CouiTopAppBar
import com.itos.coui.topappbar.TopAppBarSurface
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle

internal val CompactSearchListSpacing = CouiPageDefaults.groupSpacing / 2
// The COUI large title's blur extends below the measured top bar.
internal val LargeTopBarContentSpacing = 8.dp

@Composable
internal fun ManagerCouiCompactHeader(
    backdrop: CouiBackdrop,
    title: @Composable () -> Unit,
    navigationIcon: @Composable () -> Unit,
    actions: @Composable RowScope.() -> Unit,
    belowTitle: @Composable () -> Unit,
) {
    val colors = CouiTopAppBarDefaults.colors()
    TopAppBarSurface(
        modifier = Modifier.fillMaxWidth(),
        backdrop = backdrop,
        referenceBlurRadius = with(LocalDensity.current) { 30f.toDp() },
        bottomExtension = CompactSearchListSpacing - 2.dp,
        gradientSpeed = 3f,
    ) {
        Column {
            CompositionLocalProvider(LocalManagerCouiToolbar provides true) {
                Row(
                    modifier = Modifier.fillMaxWidth()
                        .windowInsetsPadding(CouiTopAppBarDefaults.windowInsets)
                        .height(CouiTopAppBarDefaults.height)
                        .padding(horizontal = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    CompositionLocalProvider(LocalContentColor provides colors.navigationIconColor, content = navigationIcon)
                    Box(Modifier.weight(1f).padding(horizontal = 8.dp).semantics { heading() }) {
                        CompositionLocalProvider(LocalContentColor provides colors.titleColor) {
                            ProvideTextStyle(CouiTopAppBarDefaults.titleTextStyle(), title)
                        }
                    }
                    CompositionLocalProvider(LocalContentColor provides colors.actionIconColor) { actions() }
                }
            }
            belowTitle()
        }
    }
}

class ManagerTopBarScrollBehavior internal constructor(
    internal val material: TopAppBarScrollBehavior?,
    internal val coui: CouiTopAppBarScrollBehavior?,
    internal val sharedSearchSurface: Boolean = false,
    private val offsetScale: Float = 1f,
) {
    val nestedScrollConnection: NestedScrollConnection = if (coui == null) {
        requireNotNull(material).nestedScrollConnection
    } else if (sharedSearchSurface) {
        // The standalone COUI state travels the search title's full height. Map it
        // to the manager's shorter title travel while keeping COUI's spring and snap.
        val connection = coui.nestedScrollConnection
        object : NestedScrollConnection {
            override fun onPreScroll(available: Offset, source: NestedScrollSource) =
                connection.onPreScroll(available / offsetScale, source) * offsetScale

            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource) =
                connection.onPostScroll(consumed / offsetScale, available / offsetScale, source) * offsetScale

            override suspend fun onPostFling(consumed: Velocity, available: Velocity) =
                connection.onPostFling(consumed / offsetScale, available / offsetScale) * offsetScale
        }
    } else {
        coui.nestedScrollConnection
    }

    internal fun contentPadding(padding: PaddingValues, density: Density): PaddingValues {
        val state = coui?.state ?: return padding
        if (!sharedSearchSurface) {
            val adjusted = state.contentPadding(padding, density)
            return object : PaddingValues by adjusted {
                override fun calculateTopPadding() = adjusted.calculateTopPadding() + LargeTopBarContentSpacing
            }
        }
        return object : PaddingValues by padding {
            override fun calculateTopPadding() = (padding.calculateTopPadding() +
                CompactSearchListSpacing +
                with(density) { (state.contentTranslationY * offsetScale).toDp() }).coerceAtLeast(0.dp)
        }
    }
}

@Composable
fun rememberManagerTopBarScrollBehavior(sharedSearchSurface: Boolean = false): ManagerTopBarScrollBehavior {
    if (LocalUiStyle.current == UiStyle.Coui) {
        val behavior = CouiTopAppBarDefaults.exitUntilCollapsedScrollBehavior()
        val scale = with(LocalDensity.current) {
            (CouiTopAppBarDefaults.expandedHeight.roundToPx() - CouiTopAppBarDefaults.collapsedHeight.roundToPx()) /
                CouiCollapsingAppBarDefaults.titleHeight.roundToPx().toFloat()
        }
        return remember(behavior, sharedSearchSurface, scale) {
            ManagerTopBarScrollBehavior(null, behavior, sharedSearchSurface, scale)
        }
    }
    val behavior = TopAppBarDefaults.exitUntilCollapsedScrollBehavior(rememberTopAppBarState())
    return remember(behavior) { ManagerTopBarScrollBehavior(material = behavior, coui = null) }
}

@Composable
fun ManagerLargeTopAppBar(
    title: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    navigationIcon: @Composable () -> Unit = {},
    actions: @Composable RowScope.() -> Unit = {},
    windowInsets: WindowInsets = TopAppBarDefaults.windowInsets,
    colors: TopAppBarColors = TopAppBarDefaults.topAppBarColors(),
    scrollBehavior: ManagerTopBarScrollBehavior? = null,
) {
    val backdrop = LocalManagerCouiBodyBackdrop.current
    if (LocalUiStyle.current == UiStyle.Coui && backdrop != null) {
        CompositionLocalProvider(LocalManagerCouiToolbar provides true) {
            LargeTopAppBar(
                modifier = modifier,
                title = title,
                navigationIcon = navigationIcon,
                actions = actions,
                windowInsets = windowInsets,
                backdrop = backdrop,
                scrollBehavior = scrollBehavior?.coui,
            )
        }
    } else {
        LargeFlexibleTopAppBar(
            modifier = modifier,
            title = title,
            navigationIcon = navigationIcon,
            actions = actions,
            windowInsets = windowInsets,
            colors = colors,
            scrollBehavior = scrollBehavior?.material,
        )
    }
}

@Composable
fun ManagerTopAppBar(
    title: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    navigationIcon: @Composable () -> Unit = {},
    actions: @Composable RowScope.() -> Unit = {},
    windowInsets: WindowInsets = TopAppBarDefaults.windowInsets,
    colors: TopAppBarColors = TopAppBarDefaults.topAppBarColors(),
) {
    val backdrop = LocalManagerCouiBodyBackdrop.current
    if (LocalUiStyle.current == UiStyle.Coui && backdrop != null) {
        CompositionLocalProvider(LocalManagerCouiToolbar provides true) {
            CouiTopAppBar(
                modifier = modifier,
                title = title,
                navigationIcon = navigationIcon,
                actions = actions,
                windowInsets = windowInsets,
                backdrop = backdrop,
            )
        }
    } else {
        MaterialTopAppBar(
            modifier = modifier,
            title = title,
            navigationIcon = navigationIcon,
            actions = actions,
            windowInsets = windowInsets,
            colors = colors,
        )
    }
}
