package me.weishu.kernelsu.ui.component.material

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.FabPosition
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.ScaffoldDefaults
import androidx.compose.material3.TopAppBarColors
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.contentColorFor
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import com.itos.coui.backdrop.CouiBackdrop
import com.itos.coui.backdrop.couiBackdrop
import com.itos.coui.backdrop.rememberCouiBackdrop
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle

internal val LocalManagerCouiBodyBackdrop = staticCompositionLocalOf<CouiBackdrop?> { null }

internal fun PaddingValues.withoutTopPadding(): PaddingValues = object : PaddingValues by this {
    override fun calculateTopPadding() = 0.dp
}

@Composable
fun ExpressiveScaffold(
    modifier: Modifier = Modifier,
    topBar: (@Composable () -> Unit)? = null,
    bottomBar: @Composable () -> Unit = {},
    snackbarHost: @Composable () -> Unit = {},
    floatingActionButton: @Composable () -> Unit = {},
    floatingActionButtonPosition: FabPosition = FabPosition.End,
    containerColor: Color = if (LocalUiStyle.current == UiStyle.Coui) {
        MaterialTheme.colorScheme.background
    } else {
        MaterialTheme.colorScheme.surfaceContainer
    },
    contentColor: Color = contentColorFor(containerColor),
    contentWindowInsets: WindowInsets = ScaffoldDefaults.contentWindowInsets,
    topBarScrollBehavior: ManagerTopBarScrollBehavior? = null,
    content: @Composable (PaddingValues) -> Unit,
) {
    val backdrop = if (LocalUiStyle.current == UiStyle.Coui) rememberCouiBackdrop() else null
    Scaffold(
        modifier = modifier,
        topBar = {
            if (topBar != null) {
                CompositionLocalProvider(LocalManagerCouiBodyBackdrop provides backdrop, content = topBar)
            }
        },
        bottomBar = {
            CompositionLocalProvider(LocalManagerCouiBodyBackdrop provides backdrop, content = bottomBar)
        },
        snackbarHost = snackbarHost,
        floatingActionButton = {
            CompositionLocalProvider(LocalManagerCouiBodyBackdrop provides backdrop, content = floatingActionButton)
        },
        floatingActionButtonPosition = floatingActionButtonPosition,
        containerColor = containerColor,
        contentColor = contentColor,
        contentWindowInsets = contentWindowInsets,
    ) { padding ->
        if (backdrop != null) {
            val state = topBarScrollBehavior?.coui?.state
            val density = LocalDensity.current
            val contentPadding = remember(topBarScrollBehavior, padding, density) {
                topBarScrollBehavior?.contentPadding(padding, density) ?: padding
            }
            Box(
                Modifier.fillMaxSize().couiBackdrop(backdrop).background(containerColor)
                    .then(if (state != null) Modifier.consumeWindowInsets(padding) else Modifier),
            ) {
                content(contentPadding)
            }
        } else {
            content(padding)
        }
    }
}

@Composable
fun expressiveTopAppBarColors(
    containerColor: Color = MaterialTheme.colorScheme.surfaceContainer,
    scrolledContainerColor: Color = containerColor,
): TopAppBarColors {
    val useCoui = LocalUiStyle.current == UiStyle.Coui
    return TopAppBarDefaults.topAppBarColors(
        containerColor = if (useCoui) Color.Transparent else containerColor,
        scrolledContainerColor = if (useCoui) Color.Transparent else scrolledContainerColor,
    )
}
