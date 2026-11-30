package me.weishu.kernelsu.ui.component

import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.unit.dp
import com.itos.coui.layout.CouiPageDefaults
import me.weishu.kernelsu.ui.component.material.ExpressiveScaffold
import me.weishu.kernelsu.ui.component.material.LargeTopBarContentSpacing
import me.weishu.kernelsu.ui.component.material.ManagerLargeTopAppBar
import me.weishu.kernelsu.ui.component.material.expressiveTopAppBarColors
import me.weishu.kernelsu.ui.component.material.managerVerticalScroll
import me.weishu.kernelsu.ui.component.material.rememberManagerTopBarScrollBehavior

@Composable
fun ManagerPageScaffold(
    title: String,
    actions: @Composable RowScope.() -> Unit = {},
    snackbarHost: @Composable () -> Unit = {},
    content: @Composable (Modifier) -> Unit,
) {
    val scrollState = rememberScrollState()
    val scrollBehavior = rememberManagerTopBarScrollBehavior()
    val topSpacing = if (scrollBehavior.coui != null) CouiPageDefaults.groupSpacing - LargeTopBarContentSpacing else 0.dp
    val insets = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)

    ExpressiveScaffold(
        topBar = {
            ManagerLargeTopAppBar(
                title = { Text(title) },
                actions = actions,
                colors = expressiveTopAppBarColors(),
                windowInsets = insets,
                scrollBehavior = scrollBehavior,
            )
        },
        snackbarHost = snackbarHost,
        contentWindowInsets = insets,
        topBarScrollBehavior = scrollBehavior,
    ) { padding ->
        content(
            Modifier
                .fillMaxSize()
                .nestedScroll(scrollBehavior.nestedScrollConnection)
                .managerVerticalScroll(scrollState, Modifier.padding(padding).padding(top = topSpacing))
        )
    }
}
