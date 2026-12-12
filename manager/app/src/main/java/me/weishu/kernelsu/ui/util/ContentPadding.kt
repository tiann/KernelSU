package me.weishu.kernelsu.ui.util

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp

/** Keeps Scaffold's changing insets in layout when adding fixed content spacing. */
@Composable
internal fun PaddingValues.withContentPadding(extraTop: Dp = 0.dp, bottom: Dp? = null): PaddingValues {
    val insets = this
    return remember(insets, extraTop, bottom) {
        object : PaddingValues by insets {
            override fun calculateTopPadding() = insets.calculateTopPadding() + extraTop
            override fun calculateBottomPadding() = bottom ?: insets.calculateBottomPadding()
        }
    }
}

// PullToRefresh centers its header in its own bounds and uses only top content padding.
@Composable
internal fun PaddingValues.horizontalOnly(): PaddingValues = remember(this) {
    object : PaddingValues by this {
        override fun calculateTopPadding() = 0.dp
        override fun calculateBottomPadding() = 0.dp
    }
}

@Composable
internal fun PaddingValues.verticalOnly(): PaddingValues = remember(this) {
    object : PaddingValues by this {
        override fun calculateLeftPadding(layoutDirection: LayoutDirection) = 0.dp
        override fun calculateRightPadding(layoutDirection: LayoutDirection) = 0.dp
    }
}
