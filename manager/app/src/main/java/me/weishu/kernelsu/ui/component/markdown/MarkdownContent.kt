package me.weishu.kernelsu.ui.component.markdown

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LoadingIndicator
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import top.yukonga.miuix.kmp.basic.InfiniteProgressIndicator

@Composable
fun MarkdownContent(
    content: String,
    isMarkdown: Boolean,
    restrictedBaseUrl: String? = null,
) {
    val uiMode = LocalUiMode.current
    val scroll = Modifier.fillMaxWidth().verticalScroll(rememberScrollState())
    NativeDocumentContent(
        content = content,
        baseUrl = restrictedBaseUrl,
        isMarkdown = isMarkdown,
        modifier = if (uiMode == UiMode.Miuix) scroll.animateContentSize(tween(durationMillis = 300)) else scroll,
    ) {
        Box(Modifier.fillMaxWidth().heightIn(min = 64.dp), contentAlignment = Alignment.Center) {
            when (uiMode) {
                UiMode.Material -> LoadingIndicator()
                UiMode.Miuix -> InfiniteProgressIndicator()
            }
        }
    }
}
