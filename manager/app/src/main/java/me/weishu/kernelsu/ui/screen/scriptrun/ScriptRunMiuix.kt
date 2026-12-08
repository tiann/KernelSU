package me.weishu.kernelsu.ui.screen.scriptrun

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.add
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.captionBar
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import me.weishu.kernelsu.R
import me.weishu.kernelsu.data.script.PreparedScript
import me.weishu.kernelsu.data.script.ScriptParam
import me.weishu.kernelsu.ui.component.miuix.EditText
import me.weishu.kernelsu.ui.component.miuix.GlassMenuItem
import me.weishu.kernelsu.ui.component.miuix.GlassMenuLayer
import me.weishu.kernelsu.ui.component.miuix.GlassMenuState
import me.weishu.kernelsu.ui.component.miuix.rememberGlassMenuState
import me.weishu.kernelsu.ui.theme.LocalEnableBlur
import me.weishu.kernelsu.ui.util.LocalPageBackdrop
import me.weishu.kernelsu.ui.util.ShellHighlightColors
import me.weishu.kernelsu.ui.util.overScrollTopAppBar
import me.weishu.kernelsu.ui.util.rememberBlurBackdrop
import me.weishu.kernelsu.ui.util.rememberShellHighlight
import me.weishu.kernelsu.ui.util.shouldShowSplitPane
import top.yukonga.miuix.kmp.basic.BasicComponent
import top.yukonga.miuix.kmp.basic.ButtonDefaults
import top.yukonga.miuix.kmp.basic.Card
import top.yukonga.miuix.kmp.basic.DropdownArrowEndAction
import top.yukonga.miuix.kmp.basic.Icon
import top.yukonga.miuix.kmp.basic.InfiniteProgressIndicator
import top.yukonga.miuix.kmp.basic.MiuixScrollBehavior
import top.yukonga.miuix.kmp.basic.Scaffold
import top.yukonga.miuix.kmp.basic.ScrollBehavior
import top.yukonga.miuix.kmp.basic.SmallTitle
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.basic.TextButton
import top.yukonga.miuix.kmp.blur.Backdrop
import top.yukonga.miuix.kmp.blur.LayerBackdrop
import top.yukonga.miuix.kmp.blur.layerBackdrop
import top.yukonga.miuix.kmp.glass.GlassDropdownPopup
import top.yukonga.miuix.kmp.glass.GlassIconButton
import top.yukonga.miuix.kmp.glass.GlassTopAppBar
import top.yukonga.miuix.kmp.icon.MiuixIcons
import top.yukonga.miuix.kmp.icon.symbol.ChevronBackward
import top.yukonga.miuix.kmp.icon.symbol.ExpandLess
import top.yukonga.miuix.kmp.icon.symbol.ExpandMore1
import top.yukonga.miuix.kmp.preference.SwitchPreference
import top.yukonga.miuix.kmp.symbol.toImageVector
import top.yukonga.miuix.kmp.theme.MiuixTheme
import top.yukonga.miuix.kmp.theme.MiuixTheme.colorScheme
import top.yukonga.miuix.kmp.utils.scrollEndHaptic

@Composable
internal fun ScriptRunScreenMiuix(
    state: ScriptRunUiState,
    actions: ScriptRunActions,
) {
    val enableBlur = LocalEnableBlur.current
    val scrollBehavior = MiuixScrollBehavior()
    val backdrop = rememberBlurBackdrop(enableBlur)
    val pageBackdrop = LocalPageBackdrop.current
    val menu = rememberGlassMenuState()
    val choiceMenu = remember(menu) { ScriptChoiceMenu(menu) }

    Scaffold(
        topBar = {
            TopBar(
                onBack = actions.onBack,
                scrollBehavior = scrollBehavior,
                backdrop = backdrop,
            )
        },
        contentWindowInsets = WindowInsets.systemBars.add(WindowInsets.displayCutout).only(WindowInsetsSides.Horizontal)
    ) { innerPadding ->
        val prepared = state.prepared
        Box(modifier = if (backdrop != null) Modifier.layerBackdrop(backdrop) else Modifier) {
            if (prepared == null && state.phase != ScriptRunPhase.FAILED) {
                Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        InfiniteProgressIndicator()
                        Text(
                            text = stringResource(R.string.script_preparing),
                            color = colorScheme.onSurfaceVariantSummary,
                            modifier = Modifier.padding(top = 8.dp),
                        )
                    }
                }
                return@Box
            }
            LazyColumn(
                modifier = Modifier
                    .focusRestorer()
                    .fillMaxHeight()
                    .imePadding()
                    .scrollEndHaptic()
                    .overScrollTopAppBar(scrollBehavior)
                    .nestedScroll(scrollBehavior.nestedScrollConnection)
                    .padding(top = 12.dp)
                    .padding(horizontal = 16.dp),
                contentPadding = innerPadding,
                overscrollEffect = null,
            ) {
                item {
                    if (prepared == null) {
                        Card(modifier = Modifier.fillMaxWidth()) {
                            BasicComponent(
                                title = stringResource(R.string.script_error_title),
                                summary = state.error,
                            )
                        }
                        if (state.offerInstall) InstallAnywayCardMiuix(actions)
                    } else {
                        ScriptInfoMiuix(state, prepared, actions)
                        ParamsFormMiuix(state, prepared, actions, choiceMenu)
                        SourceSectionMiuix(prepared)
                        TextButton(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(top = 12.dp),
                            text = stringResource(R.string.script_run),
                            enabled = state.canRun,
                            colors = ButtonDefaults.textButtonColorsPrimary(),
                            onClick = actions.onRun,
                        )
                    }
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

    // Keep the multiline dropdown outside the page backdrop capture.
    GlassMenuLayer(menu) {
        choiceMenu.popup?.let { popup ->
            ScriptChoicePopupMiuix(
                popup = popup,
                value = state.values[popup.param.key] ?: popup.param.defaultValue,
                show = menu.isOpen,
                backdrop = pageBackdrop,
                onDismiss = menu::dismiss,
                onSelect = { actions.onValueChange(popup.param.key, it) },
            )
        }
    }
}

@Composable
private fun ScriptInfoMiuix(state: ScriptRunUiState, prepared: PreparedScript, actions: ScriptRunActions) {
    val context = LocalContext.current
    val manifest = prepared.manifest
    Card(modifier = Modifier.fillMaxWidth()) {
        BasicComponent(
            title = manifest.name,
            summary = buildString {
                append(scriptSubtitle(manifest.id, manifest.version, manifest.versionCode))
                if (manifest.author.isNotBlank()) {
                    append('\n').append(stringResource(R.string.module_author)).append(": ").append(manifest.author)
                }
                if (manifest.description.isNotBlank()) append('\n').append(manifest.description)
            },
        )
        BasicComponent(
            title = stringResource(R.string.script_notice),
            summary = lastRunText(context, state.lastRun),
        )
    }
    if (state.offerInstall) InstallAnywayCardMiuix(actions)
}

/** A local ZIP can still be installed as a module, also when it cannot be run as a script. */
@Composable
private fun InstallAnywayCardMiuix(actions: ScriptRunActions) {
    Card(
        modifier = Modifier
            .padding(top = 12.dp)
            .fillMaxWidth()
    ) {
        BasicComponent(summary = stringResource(R.string.script_local_notice))
        TextButton(
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = 16.dp, end = 16.dp, bottom = 16.dp),
            text = stringResource(R.string.script_install_anyway),
            onClick = actions.onInstallAsModule,
        )
    }
}

@Composable
private fun ParamsFormMiuix(
    state: ScriptRunUiState,
    prepared: PreparedScript,
    actions: ScriptRunActions,
    choiceMenu: ScriptChoiceMenu,
) {
    val params = prepared.params.params
    if (params.isEmpty()) return
    SmallTitle(text = stringResource(R.string.script_params), modifier = Modifier.padding(top = 6.dp))
    Card(modifier = Modifier.fillMaxWidth()) {
        params.forEach { param ->
            val value = state.values[param.key] ?: param.defaultValue
            val error = state.errors[param.key]
            when (param) {
                is ScriptParam.Bool -> SwitchPreference(
                    title = param.label,
                    summary = param.description,
                    checked = value == "true",
                    onCheckedChange = { actions.onValueChange(param.key, it.toString()) },
                )

                is ScriptParam.Choice -> key(prepared, param.key) {
                    ScriptChoiceRowMiuix(param, value, choiceMenu)
                }

                is ScriptParam.Text, is ScriptParam.Integer -> {
                    EditText(
                        title = param.label,
                        value = value,
                        onValueChange = { actions.onValueChange(param.key, it) },
                        summary = error?.let { paramErrorText(param, it) } ?: param.description,
                        keyboardOptions = if (param is ScriptParam.Integer) {
                            KeyboardOptions(keyboardType = integerKeyboardType(param))
                        } else {
                            KeyboardOptions.Default
                        },
                        isError = error != null,
                    )
                }
            }
        }
    }
}

private class ScriptChoiceAnchor {
    var coordinates: LayoutCoordinates? = null

    fun bounds(): Rect? = coordinates?.takeIf { it.isAttached }?.boundsInWindow()?.takeUnless { it.isEmpty }
}

private class ScriptChoicePopup(val param: ScriptParam.Choice, val anchor: ScriptChoiceAnchor, bounds: Rect) {
    var anchorBounds by mutableStateOf(bounds)
}

private class ScriptChoiceMenu(private val menu: GlassMenuState) {
    var popup by mutableStateOf<ScriptChoicePopup?>(null)
        private set

    fun open(param: ScriptParam.Choice, anchor: ScriptChoiceAnchor, bounds: Rect) {
        popup = ScriptChoicePopup(param, anchor, bounds)
        menu.open()
    }

    fun updateAnchor(anchor: ScriptChoiceAnchor) {
        val current = popup?.takeIf { it.anchor === anchor } ?: return
        val bounds = anchor.bounds()
        if (bounds == null) {
            // Keep the last valid endpoint while the popup exits.
            menu.dismiss()
        } else {
            current.anchorBounds = bounds
        }
    }
}

@Composable
private fun ScriptChoiceRowMiuix(param: ScriptParam.Choice, value: String, menu: ScriptChoiceMenu) {
    val anchor = remember { ScriptChoiceAnchor() }
    DisposableEffect(anchor, menu) {
        onDispose {
            anchor.coordinates = null
            menu.updateAnchor(anchor)
        }
    }
    val hapticFeedback = LocalHapticFeedback.current
    val selected = param.options.firstOrNull { it.value == value } ?: param.options.firstOrNull()
    val actionColor = colorScheme.onSurfaceVariantActions
    BasicComponent(
        modifier = Modifier.onGloballyPositioned {
            anchor.coordinates = it
            menu.updateAnchor(anchor)
        },
        title = param.label,
        summary = param.description,
        endActions = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                val label = selected?.let { it.label ?: it.value }
                if (!label.isNullOrEmpty()) {
                    Text(
                        text = label,
                        modifier = Modifier.padding(end = 8.dp).weight(1f, fill = false),
                        fontSize = MiuixTheme.textStyles.body2.fontSize,
                        color = actionColor,
                        textAlign = TextAlign.End,
                    )
                }
                DropdownArrowEndAction(actionColor = actionColor)
            }
        },
        role = Role.DropdownList,
        enabled = param.options.isNotEmpty(),
        onClick = {
            anchor.bounds()?.let { bounds ->
                hapticFeedback.performHapticFeedback(HapticFeedbackType.ContextClick)
                menu.open(param, anchor, bounds)
            }
        },
    )
}

@Composable
private fun BoxScope.ScriptChoicePopupMiuix(
    popup: ScriptChoicePopup,
    value: String,
    show: Boolean,
    backdrop: Backdrop?,
    onDismiss: () -> Unit,
    onSelect: (String) -> Unit,
) {
    val hapticFeedback = LocalHapticFeedback.current
    val options = popup.param.options
    val selectedIndex = options.indexOfFirst { it.value == value }.coerceAtLeast(0)
    GlassDropdownPopup(
        show = show,
        onDismissRequest = onDismiss,
        anchorBounds = popup.anchorBounds,
        backdrop = backdrop,
    ) {
        options.forEachIndexed { index, option ->
            GlassMenuItem(text = option.label ?: option.value, selected = index == selectedIndex) {
                hapticFeedback.performHapticFeedback(HapticFeedbackType.Confirm)
                onDismiss()
                onSelect(option.value)
            }
        }
    }
}

@Composable
private fun SourceSectionMiuix(prepared: PreparedScript) {
    var expanded by rememberSaveable { mutableStateOf(false) }
    Card(
        modifier = Modifier
            .padding(top = 12.dp)
            .fillMaxWidth()
    ) {
        BasicComponent(
            title = stringResource(R.string.script_source),
            summary = if (prepared.actionSourceTruncated) stringResource(R.string.script_source_truncated) else null,
            onClick = { expanded = !expanded },
            endActions = {
                Icon(
                    if (expanded) MiuixIcons.Symbol.ExpandLess.toImageVector() else MiuixIcons.Symbol.ExpandMore1.toImageVector(),
                    modifier = Modifier.size(16.dp),
                    tint = colorScheme.onSurfaceVariantActions,
                    contentDescription = null,
                )
            }
        )
        if (expanded) {
            val source = rememberShellHighlight(
                prepared.actionSource,
                ShellHighlightColors.forBackground(colorScheme.surfaceContainer),
            )
            SelectionContainer {
                Text(
                    text = source,
                    fontFamily = FontFamily.Monospace,
                    fontSize = 12.sp,
                    softWrap = false,
                    modifier = Modifier
                        .horizontalScroll(rememberScrollState())
                        .padding(start = 16.dp, end = 16.dp, bottom = 16.dp),
                )
            }
        }
    }
}

@Composable
private fun TopBar(
    onBack: () -> Unit,
    scrollBehavior: ScrollBehavior,
    backdrop: LayerBackdrop?,
) {
    GlassTopAppBar(
        backdrop = backdrop,
        progressiveBlur = true,
        expandable = !shouldShowSplitPane(),
        title = stringResource(R.string.script_run_title),
        navigationIcon = {
            GlassIconButton(onClick = onBack) {
                val layoutDirection = LocalLayoutDirection.current
                Icon(
                    modifier = Modifier.size(28.dp).graphicsLayer {
                        if (layoutDirection == LayoutDirection.Rtl) scaleX = -1f
                    },
                    imageVector = MiuixIcons.Symbol.ChevronBackward.toImageVector(),
                    tint = colorScheme.onSurface,
                    contentDescription = null,
                )
            }
        },
        scrollBehavior = scrollBehavior
    )
}
