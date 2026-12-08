package me.weishu.kernelsu.ui.util

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import top.yukonga.miuix.kmp.basic.ScrollBehavior
import top.yukonga.miuix.kmp.utils.overScrollVertical

@Composable
internal fun rememberTopBarOverlap(listState: LazyListState, scrollBehavior: ScrollBehavior, hasList: Boolean = true) =
    remember(listState, scrollBehavior, hasList) {
        derivedStateOf {
            (hasList && listState.canScrollBackward) || scrollBehavior.state.overscrollOffset < -1f
        }
    }

@Composable
internal fun Modifier.overScrollTopAppBar(scrollBehavior: ScrollBehavior): Modifier {
    val state = scrollBehavior.state
    val onOffsetChanged: (Float) -> Unit = remember(state) { { state.overscrollOffset = it } }
    return overScrollVertical(onOffsetChanged = onOffsetChanged)
}
