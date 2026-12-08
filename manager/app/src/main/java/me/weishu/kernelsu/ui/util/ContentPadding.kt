package me.weishu.kernelsu.ui.util

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.unit.Dp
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
