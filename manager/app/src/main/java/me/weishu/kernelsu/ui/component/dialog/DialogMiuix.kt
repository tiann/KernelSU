package me.weishu.kernelsu.ui.component.dialog

import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import me.weishu.kernelsu.R
import me.weishu.kernelsu.data.registry.RegistryUrls
import me.weishu.kernelsu.ui.component.markdown.MarkdownContent
import me.weishu.kernelsu.ui.util.LocalPageBackdrop
import top.yukonga.miuix.kmp.basic.InfiniteProgressIndicator
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.glass.GlassDialog
import top.yukonga.miuix.kmp.glass.GlassDialogButton
import top.yukonga.miuix.kmp.glass.GlassDialogButtonRole
import top.yukonga.miuix.kmp.layout.DialogDefaults
import top.yukonga.miuix.kmp.theme.MiuixTheme

private val LocalGlassModalFocus = staticCompositionLocalOf<GlassModalFocusState?> { null }

private class GlassModalPanel(private val initialFocus: FocusRequester) {
    val group = FocusRequester()
    private var hasSavedFocus = false

    fun saveFocus() {
        hasSavedFocus = group.saveFocusedChild()
    }

    fun requestFocus(): Boolean {
        val restored = hasSavedFocus && group.restoreFocusedChild()
        hasSavedFocus = false
        return restored || initialFocus.requestFocus()
    }
}

private class GlassModalFocusState(private val currentDestination: () -> Any?) {
    val page = FocusRequester()
    private val panels = mutableStateListOf<GlassModalPanel>()
    val activePanel: GlassModalPanel? get() = panels.lastOrNull()
    var hasSavedFocus by mutableStateOf(false)
        private set
    private var savedDestination: Any? = null

    fun attach(panel: GlassModalPanel) {
        val previousPanel = activePanel
        if (previousPanel != null) {
            previousPanel.saveFocus()
        } else if (!hasSavedFocus) {
            hasSavedFocus = page.saveFocusedChild()
            if (hasSavedFocus) savedDestination = currentDestination()
        }
        panels.add(panel)
    }

    fun detach(panel: GlassModalPanel) {
        panels.remove(panel)
    }

    fun restorePageFocus() {
        if (panels.isNotEmpty() || !hasSavedFocus) return
        hasSavedFocus = false
        if (savedDestination == currentDestination()) page.restoreFocusedChild()
        savedDestination = null
    }
}

@Composable
internal fun GlassModalFocusHost(
    activeDestination: Any? = null,
    content: @Composable () -> Unit,
) {
    val destination by rememberUpdatedState(activeDestination)
    val state = remember { GlassModalFocusState { destination } }
    val shouldRestore = state.activePanel == null && state.hasSavedFocus
    LaunchedEffect(shouldRestore) {
        if (shouldRestore) {
            // Let the closing panel detach and any replacement panel register first.
            withFrameNanos { }
            state.restorePageFocus()
        }
    }
    Box(
        modifier = Modifier
            .focusRequester(state.page)
            .focusProperties {
                onEnter = { if (state.activePanel != null) cancelFocusChange() }
            }
            .focusGroup(),
        propagateMinConstraints = true,
    ) {
        CompositionLocalProvider(LocalGlassModalFocus provides state, content = content)
    }
}

@Composable
internal fun ModalGlassDialog(
    show: Boolean,
    initialFocus: FocusRequester,
    onDismissRequest: () -> Unit,
    modifier: Modifier = Modifier,
    title: String? = null,
    summary: String? = null,
    insideMargin: DpSize = DialogDefaults.insideMargin,
    firstFocus: FocusRequester = initialFocus,
    lastFocus: FocusRequester = initialFocus,
    dismissOnBack: Boolean = true,
    content: @Composable () -> Unit,
) {
    val state = LocalGlassModalFocus.current
    val panel = remember(initialFocus) { GlassModalPanel(initialFocus) }
    val isActive = { state == null || state.activePanel === panel }
    GlassDialog(
        backdrop = LocalPageBackdrop.current,
        show = show,
        modifier = modifier
            .focusRequester(panel.group)
            .focusProperties {
                onExit = {
                    if (isActive()) {
                        val wrapTo = when (requestedFocusDirection) {
                            FocusDirection.Next -> firstFocus
                            FocusDirection.Previous -> lastFocus
                            else -> null
                        }
                        if (wrapTo?.requestFocus() != true) cancelFocusChange()
                    }
                }
                onEnter = { if (!isActive()) cancelFocusChange() }
            }
            .focusGroup(),
        title = title,
        summary = summary,
        insideMargin = insideMargin,
        onDismissRequest = { if (show && isActive()) onDismissRequest() },
    ) {
        // GlassDialog keeps its panel and scrim mounted until its exit animation finishes.
        DisposableEffect(state, panel) {
            state?.attach(panel)
            onDispose { state?.detach(panel) }
        }
        val active = isActive()
        val focusManager = LocalFocusManager.current
        LaunchedEffect(active, panel) {
            if (active && isActive() && !panel.requestFocus()) {
                focusManager.clearFocus(force = true)
                panel.requestFocus()
            }
        }
        NavigationBackHandler(
            state = rememberNavigationEventState(NavigationEventInfo.None),
            isBackEnabled = active && (!show || !dismissOnBack),
            onBackCompleted = {},
        )
        CompositionLocalProvider(LocalGlassModalFocus provides state, content = content)
    }
}

internal fun Modifier.dialogActionFocus(requester: FocusRequester, enabled: Boolean = true): Modifier =
    focusRequester(requester).focusProperties { canFocus = enabled }

@Composable
fun LoadingDialogMiuix(
    showDialog: MutableState<Boolean>,
) {
    val initialFocus = remember { FocusRequester() }
    ModalGlassDialog(
        initialFocus = initialFocus,
        dismissOnBack = false,
        onDismissRequest = {},
        show = showDialog.value,
        content = {
            Box(
                modifier = Modifier.fillMaxWidth().focusRequester(initialFocus).focusable(),
                contentAlignment = Alignment.CenterStart
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.Start,
                ) {
                    InfiniteProgressIndicator(
                        color = MiuixTheme.colorScheme.onBackground
                    )
                    Text(
                        modifier = Modifier.padding(start = 12.dp),
                        text = stringResource(R.string.processing),
                        fontWeight = FontWeight.Medium
                    )
                }
            }
        }
    )
}

@Composable
fun ConfirmDialogMiuix(
    visuals: ConfirmDialogVisuals,
    confirm: () -> Unit,
    dismiss: () -> Unit,
    showDialog: MutableState<Boolean>
) {
    val finish: (() -> Unit) -> Unit = { onResult ->
        if (showDialog.value) {
            showDialog.value = false
            onResult()
        }
    }
    GlassConfirmDialog(
        visuals = visuals,
        show = showDialog.value,
        confirm = { finish(confirm) },
        dismiss = { finish(dismiss) },
    )
}

@Composable
internal fun GlassConfirmDialog(
    visuals: ConfirmDialogVisuals,
    show: Boolean,
    confirm: () -> Unit,
    dismiss: () -> Unit,
) {
    val cancelFocus = remember { FocusRequester() }
    val confirmFocus = remember { FocusRequester() }
    ModalGlassDialog(
        show = show,
        initialFocus = cancelFocus,
        lastFocus = confirmFocus,
        modifier = Modifier.windowInsetsPadding(WindowInsets.systemBars.only(WindowInsetsSides.Top)),
        title = visuals.title,
        onDismissRequest = dismiss,
        content = {
            Layout(
                content = {
                    visuals.content?.let { content ->
                        when {
                            // Registry content (and any HTML, which only comes from the registry) is rendered locked down.
                        visuals.isRestricted || visuals.isHtml -> MarkdownContent(
                            content = content,
                            isMarkdown = !visuals.isHtml,
                            restrictedBaseUrl = RegistryUrls.DEFAULT_BASE_URL,
                        )
                        visuals.isMarkdown -> MarkdownContent(content = content, isMarkdown = true)
                        else -> Text(text = content)
                        }
                    }
                    Row(
                        horizontalArrangement = Arrangement.SpaceBetween,
                        modifier = Modifier.padding(top = 12.dp)
                    ) {
                        GlassDialogButton(
                            onClick = dismiss,
                            modifier = Modifier.weight(1f).dialogActionFocus(cancelFocus)
                        ) { Text(visuals.dismiss ?: stringResource(android.R.string.cancel)) }
                        Spacer(Modifier.width(20.dp))
                        GlassDialogButton(
                            onClick = confirm,
                            modifier = Modifier.weight(1f).dialogActionFocus(confirmFocus),
                            role = GlassDialogButtonRole.Primary,
                        ) { Text(visuals.confirm ?: stringResource(android.R.string.ok)) }
                    }
                }
            ) { measurables, constraints ->
                if (measurables.size != 2) {
                    val button = measurables[0].measure(constraints)
                    layout(constraints.maxWidth, button.height) {
                        button.place(0, 0)
                    }
                } else {
                    val button = measurables[1].measure(constraints)
                    val lazyList = measurables[0].measure(constraints.copy(maxHeight = constraints.maxHeight - button.height))
                    layout(constraints.maxWidth, lazyList.height + button.height) {
                        lazyList.place(0, 0)
                        button.place(0, lazyList.height)
                    }
                }
            }
        }
    )
}
