package me.weishu.kernelsu.ui.component.material

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.rememberOverscrollEffect
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.itos.coui.scroll.couiVerticalScroll
import com.itos.coui.scroll.rememberCouiOverscrollEffect
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle

@Composable
internal fun rememberManagerOverscrollEffect() = if (LocalUiStyle.current == UiStyle.Coui) {
    rememberCouiOverscrollEffect()
} else {
    rememberOverscrollEffect()
}

@Composable
internal fun Modifier.managerVerticalScroll(state: ScrollState, padding: Modifier = Modifier) =
    if (LocalUiStyle.current == UiStyle.Coui) {
        couiVerticalScroll(state).then(padding)
    } else {
        then(padding).verticalScroll(state)
    }
