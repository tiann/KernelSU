package me.weishu.kernelsu.ui.screen.flash

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.add
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.captionBar
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.component.KeyEventBlocker
import me.weishu.kernelsu.ui.component.dialog.ModalGlassDialog
import me.weishu.kernelsu.ui.component.dialog.dialogActionFocus
import me.weishu.kernelsu.ui.theme.LocalEnableBlur
import me.weishu.kernelsu.ui.util.overScrollTopAppBar
import me.weishu.kernelsu.ui.util.rememberBlurBackdrop
import top.yukonga.miuix.kmp.basic.Icon
import top.yukonga.miuix.kmp.basic.InfiniteProgressIndicator
import top.yukonga.miuix.kmp.basic.MiuixScrollBehavior
import top.yukonga.miuix.kmp.basic.Scaffold
import top.yukonga.miuix.kmp.basic.ScrollBehavior
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.blur.LayerBackdrop
import top.yukonga.miuix.kmp.blur.layerBackdrop
import top.yukonga.miuix.kmp.glass.GlassDialogButton
import top.yukonga.miuix.kmp.glass.GlassDialogButtonRole
import top.yukonga.miuix.kmp.glass.GlassFloatingActionButton
import top.yukonga.miuix.kmp.glass.GlassIconButton
import top.yukonga.miuix.kmp.glass.GlassTopAppBar
import top.yukonga.miuix.kmp.icon.MiuixIcons
import top.yukonga.miuix.kmp.icon.symbol.ChevronBackward
import top.yukonga.miuix.kmp.icon.symbol.Share
import top.yukonga.miuix.kmp.symbol.toImageVector
import top.yukonga.miuix.kmp.theme.MiuixTheme
import top.yukonga.miuix.kmp.theme.MiuixTheme.colorScheme
import top.yukonga.miuix.kmp.utils.scrollEndHaptic

/**
 * @author weishu
 * @date 2023/1/1.
 */


// Lets you flash modules sequentially when multiple zipUris are selected
@Composable
fun FlashScreenMiuix(
    state: FlashUiState,
    actions: FlashScreenActions,
) {
    val enableBlur = LocalEnableBlur.current
    val scrollState = rememberScrollState()
    val scrollBehavior = MiuixScrollBehavior()
    val backdrop = rememberBlurBackdrop(enableBlur)
    val blockVolumeKeys: (KeyEvent) -> Boolean = { it.key == Key.VolumeDown || it.key == Key.VolumeUp }

    val countdown = rememberJailbreakWarningCountdown(state.showJailbreakWarning)
    val cancelFocus = remember { FocusRequester() }
    val confirmFocus = remember { FocusRequester() }
    ModalGlassDialog(
        show = state.showJailbreakWarning,
        initialFocus = cancelFocus,
        lastFocus = if (countdown == 0) confirmFocus else cancelFocus,
        modifier = Modifier.onPreviewKeyEvent(blockVolumeKeys),
        title = stringResource(android.R.string.dialog_alert_title),
        summary = stringResource(R.string.jailbreak_flash_warning),
        onDismissRequest = actions.onDismissJailbreakWarning,
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            GlassDialogButton(
                modifier = Modifier.weight(1f).dialogActionFocus(cancelFocus),
                onClick = actions.onDismissJailbreakWarning,
            ) {
                Text(stringResource(android.R.string.cancel), style = MiuixTheme.textStyles.button)
            }
            GlassDialogButton(
                modifier = Modifier.weight(1f).dialogActionFocus(confirmFocus, enabled = countdown == 0),
                enabled = countdown == 0,
                onClick = actions.onConfirmJailbreakWarning,
                role = GlassDialogButtonRole.Primary,
            ) {
                Text(
                    if (countdown > 0) {
                        stringResource(R.string.jailbreak_flash_warning_countdown, countdown)
                    } else {
                        stringResource(R.string.install_next)
                    },
                    style = MiuixTheme.textStyles.button
                )
            }
        }
    }

    Scaffold(
        topBar = {
            TopBar(
                state.flashingStatus,
                onBack = actions.onBack,
                onSave = actions.onSaveLog,
                backdrop = backdrop,
                scrollBehavior = scrollBehavior,
                isContentScrolled = scrollState.canScrollBackward,
            )
        },
        floatingActionButton = {
            if (state.flashingStatus == FlashingStatus.SUCCESS) {
                val isRebootAction = state.showRebootAction
                GlassFloatingActionButton(
                    backdrop = backdrop,
                    modifier = Modifier
                        .padding(
                            bottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() +
                                    WindowInsets.captionBar.asPaddingValues().calculateBottomPadding() + 20.dp,
                            end = 20.dp
                        ),
                    onClick = {
                        if (!state.actionInProgress) {
                            if (isRebootAction) actions.onReboot() else actions.onClose()
                        }
                    },
                    content = {
                        if (state.actionInProgress) {
                            InfiniteProgressIndicator(color = colorScheme.onPrimary)
                        } else {
                            Icon(
                                if (isRebootAction) Icons.Rounded.Refresh else Icons.Rounded.Close,
                                if (isRebootAction) stringResource(id = state.rebootLabelRes) else stringResource(id = R.string.close),
                                Modifier.size(28.dp),
                                tint = colorScheme.onPrimary
                            )
                        }
                    },
                )
            }
        },
        popupHost = { },
        contentWindowInsets = WindowInsets.systemBars.add(WindowInsets.displayCutout).only(WindowInsetsSides.Horizontal)
    ) { innerPadding ->
        val layoutDirection = LocalLayoutDirection.current
        KeyEventBlocker(blockVolumeKeys)

        Box(modifier = if (backdrop != null) Modifier.layerBackdrop(backdrop) else Modifier) {
            Column(
                modifier = Modifier
                    .fillMaxSize(1f)
                    .scrollEndHaptic()
                    .padding(
                        start = innerPadding.calculateStartPadding(layoutDirection),
                        end = innerPadding.calculateEndPadding(layoutDirection),
                    )
                    .overScrollTopAppBar(scrollBehavior)
                    .verticalScroll(state = scrollState, overscrollEffect = null),
            ) {
                LaunchedEffect(state.text) {
                    scrollState.animateScrollTo(scrollState.maxValue)
                }
                Spacer(Modifier.height(innerPadding.calculateTopPadding()))
                Text(
                    modifier = Modifier.padding(8.dp),
                    text = state.text,
                    fontSize = 12.sp,
                    fontFamily = FontFamily.Monospace,
                )
                Spacer(
                    Modifier.height(
                        12.dp + WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() +
                                WindowInsets.captionBar.asPaddingValues().calculateBottomPadding()
                    )
                )
            }
        }
    }
}


@Composable
private fun TopBar(
    status: FlashingStatus,
    onBack: () -> Unit = {},
    onSave: () -> Unit = {},
    backdrop: LayerBackdrop?,
    scrollBehavior: ScrollBehavior,
    isContentScrolled: Boolean,
) {
    GlassTopAppBar(
        backdrop = backdrop,
        progressiveBlur = true,
        expandable = false,
        scrollBehavior = scrollBehavior,
        isContentScrolled = isContentScrolled,
        title = stringResource(
            when (status) {
                FlashingStatus.FLASHING -> R.string.flashing
                FlashingStatus.SUCCESS -> R.string.flash_success
                FlashingStatus.FAILED -> R.string.flash_failed
            }
        ),
        navigationIcon = {
            GlassIconButton(
                onClick = onBack
            ) {
                val layoutDirection = LocalLayoutDirection.current
                Icon(
                    modifier = Modifier.size(28.dp).graphicsLayer {
                        if (layoutDirection == LayoutDirection.Rtl) scaleX = -1f
                    },
                    imageVector = MiuixIcons.Symbol.ChevronBackward.toImageVector(),
                    contentDescription = null,
                    tint = colorScheme.onBackground
                )
            }
        },
        actions = {
            GlassIconButton(
                onClick = onSave
            ) {
                Icon(
                    modifier = Modifier.size(28.dp),
                    imageVector = MiuixIcons.Symbol.Share.toImageVector(),
                    contentDescription = stringResource(id = R.string.save_log),
                    tint = colorScheme.onBackground
                )
            }
        },
    )
}
