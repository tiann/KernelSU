package me.weishu.kernelsu.ui.screen.sulog

import androidx.compose.foundation.Image
import androidx.compose.foundation.basicMarquee
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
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
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.component.ScrollToTopOnChange
import me.weishu.kernelsu.ui.component.SearchStatus
import me.weishu.kernelsu.ui.component.miuix.GlassMenuButton
import me.weishu.kernelsu.ui.component.miuix.GlassSearchButton
import me.weishu.kernelsu.ui.component.miuix.SearchPager
import me.weishu.kernelsu.ui.component.miuix.WarningCard
import me.weishu.kernelsu.ui.component.miuix.searchPageModifier
import me.weishu.kernelsu.ui.component.statustag.StatusTag
import me.weishu.kernelsu.ui.theme.LocalEnableBlur
import me.weishu.kernelsu.ui.util.LocalPageBackdrop
import me.weishu.kernelsu.ui.util.SulogEntry
import me.weishu.kernelsu.ui.util.SulogEventFilter
import me.weishu.kernelsu.ui.util.SulogFile
import me.weishu.kernelsu.ui.util.overScrollTopAppBar
import me.weishu.kernelsu.ui.util.rememberBlurBackdrop
import me.weishu.kernelsu.ui.util.rememberTopBarOverlap
import me.weishu.kernelsu.ui.util.shouldShowSplitPane
import me.weishu.kernelsu.ui.util.horizontalOnly
import me.weishu.kernelsu.ui.util.verticalOnly
import me.weishu.kernelsu.ui.util.withContentPadding
import top.yukonga.miuix.kmp.basic.ButtonDefaults
import top.yukonga.miuix.kmp.basic.Card
import top.yukonga.miuix.kmp.basic.Icon
import top.yukonga.miuix.kmp.basic.MiuixScrollBehavior
import top.yukonga.miuix.kmp.basic.PullToRefresh
import top.yukonga.miuix.kmp.basic.Scaffold
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.basic.TextButton
import top.yukonga.miuix.kmp.basic.rememberPullToRefreshState
import top.yukonga.miuix.kmp.blur.layerBackdrop
import top.yukonga.miuix.kmp.glass.GlassDialog
import top.yukonga.miuix.kmp.glass.GlassDialogButton
import top.yukonga.miuix.kmp.glass.GlassDialogButtonRole
import top.yukonga.miuix.kmp.glass.GlassDropdownPreference
import top.yukonga.miuix.kmp.glass.GlassIconButton
import top.yukonga.miuix.kmp.glass.GlassPopupItem
import top.yukonga.miuix.kmp.glass.GlassTopAppBar
import top.yukonga.miuix.kmp.glass.glassSearchBarTransition
import top.yukonga.miuix.kmp.icon.MiuixIcons
import top.yukonga.miuix.kmp.icon.symbol.ChevronBackward
import top.yukonga.miuix.kmp.icon.symbol.ChevronForward
import top.yukonga.miuix.kmp.icon.symbol.Delete
import top.yukonga.miuix.kmp.icon.symbol.Filter
import top.yukonga.miuix.kmp.symbol.toImageVector
import top.yukonga.miuix.kmp.theme.MiuixTheme
import top.yukonga.miuix.kmp.theme.MiuixTheme.colorScheme
import top.yukonga.miuix.kmp.theme.MiuixTheme.isDynamicColor
import top.yukonga.miuix.kmp.utils.scrollEndHaptic

@Composable
fun SulogScreenMiuix(
    state: SulogScreenState,
    actions: SulogActions,
) {
    val enableBlur = LocalEnableBlur.current
    val scrollBehavior = MiuixScrollBehavior()
    val backdrop = rememberBlurBackdrop(enableBlur)
    val pullToRefreshState = rememberPullToRefreshState()
    val listState = rememberLazyListState()
    val refreshTexts = listOf(
        stringResource(R.string.refresh_pulling),
        stringResource(R.string.refresh_release),
        stringResource(R.string.refresh_refresh),
        stringResource(R.string.refresh_complete),
    )
    var searchExpanded by rememberSaveable { mutableStateOf(false) }
    var selectedEntry by remember { mutableStateOf<SulogEntry?>(null) }

    val searchStatus = SearchStatus(
        label = "",
        searchText = state.searchText,
        current = if (searchExpanded) SearchStatus.Status.EXPANDED else SearchStatus.Status.COLLAPSED,
        resultStatus = if (state.searchText.isBlank()) SearchStatus.ResultStatus.DEFAULT else SearchStatus.ResultStatus.SHOW,
    )

    fun onSearchStatusChange(nextStatus: SearchStatus) {
        searchExpanded = nextStatus.shouldExpand()
        actions.onSearchTextChange(nextStatus.searchText)
    }

    SulogDetailDialog(
        show = selectedEntry != null,
        entry = selectedEntry,
        onDismiss = { selectedEntry = null },
    )

    Box(Modifier.fillMaxSize()) {
        Scaffold(
            modifier = searchStatus.searchPageModifier(),
            topBar = {
                val overlap = rememberTopBarOverlap(listState, scrollBehavior)
                GlassTopAppBar(
                    expandable = !shouldShowSplitPane(),
                    contentModifier = Modifier.glassSearchBarTransition(searchStatus.shouldExpand(), enableBlur) { 1f },
                    backdrop = backdrop,
                    progressiveBlur = true,
                    title = stringResource(R.string.settings_sulog),
                    navigationIcon = {
                        GlassIconButton(
                            onClick = actions.onBack,
                        ) {
                            val layoutDirection = LocalLayoutDirection.current
                            Icon(
                                modifier = Modifier.size(28.dp).graphicsLayer {
                                    if (layoutDirection == LayoutDirection.Rtl) scaleX = -1f
                                },
                                imageVector = MiuixIcons.Symbol.ChevronBackward.toImageVector(),
                                contentDescription = null,
                                tint = colorScheme.onSurface,
                            )
                        }
                    },
                    actions = {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            GlassSearchButton(searchStatus.label) {
                                onSearchStatusChange(searchStatus.copy(current = SearchStatus.Status.EXPANDED))
                            }
                            GlassIconButton(
                                onClick = actions.onCleanFile,
                            ) {
                                Icon(
                                    modifier = Modifier.size(28.dp),
                                    imageVector = MiuixIcons.Symbol.Delete.toImageVector(),
                                    tint = colorScheme.onSurface,
                                    contentDescription = stringResource(R.string.sulog_clean_title),
                                )
                            }

                            GlassMenuButton(
                                icon = MiuixIcons.Symbol.Filter.toImageVector(),
                                contentDescription = stringResource(R.string.sulog_filter_title),
                            ) {
                                SulogEventFilter.entries.forEach { filter ->
                                    GlassPopupItem(
                                        text = sulogFilterLabel(filter),
                                        selected = filter in state.selectedFilters,
                                        onClick = { actions.onToggleFilter(filter) },
                                    )
                                }
                            }
                        }
                    },
                    scrollBehavior = scrollBehavior,
                    isContentScrolled = overlap.value,
                    backgroundAlpha = { if (overlap.value) 1f else 0f },
                )
            },
            popupHost = {},
            contentWindowInsets = WindowInsets.systemBars.add(WindowInsets.displayCutout).only(WindowInsetsSides.Horizontal),
        ) { innerPadding ->
            val contentPadding = innerPadding.verticalOnly().withContentPadding(extraTop = 6.dp)
            PullToRefresh(
                modifier = (if (backdrop != null) Modifier.layerBackdrop(backdrop) else Modifier)
                    .padding(innerPadding.horizontalOnly()),
                isRefreshing = state.isLoading || state.isRefreshing,
                pullToRefreshState = pullToRefreshState,
                onRefresh = actions.onRefresh,
                refreshTexts = refreshTexts,
                contentPadding = contentPadding,
            ) {
                val latestBrowseEntries = rememberUpdatedState(state.browseEntries)
                ScrollToTopOnChange(
                    listState,
                    state.selectedFilters,
                    state.selectedFilePath,
                ) { latestBrowseEntries.value }
                SulogBrowseList(
                    listState = listState,
                    modifier = Modifier
                        .fillMaxHeight()
                        .scrollEndHaptic()
                        .overScrollTopAppBar(scrollBehavior)
                        .nestedScroll(scrollBehavior.nestedScrollConnection),
                    contentPadding = contentPadding,
                    sulogStatus = state.sulogStatus,
                    isSulogEnabled = state.isSulogEnabled,
                    files = state.files,
                    selectedFilePath = state.selectedFilePath,
                    entries = state.browseEntries,
                    errorMessage = state.errorMessage,
                    onEnableSulog = actions.onEnableSulog,
                    onSelectFile = actions.onSelectFile,
                    onEntryClick = { selectedEntry = it },
                )
            }
        }

        searchStatus.SearchPager(
            onSearchStatusChange = ::onSearchStatusChange,
        ) { searchListState, searchPadding ->
            LazyColumn(
                state = searchListState,
                contentPadding = searchPadding,
                overscrollEffect = null,
                modifier = Modifier.fillMaxSize(),
            ) {
                item {
                    Spacer(Modifier.height(6.dp))
                }
                sulogEntriesSection(
                    entries = state.visibleEntries,
                    errorMessage = state.errorMessage,
                    onEntryClick = { selectedEntry = it },
                )
            }
        }
    }
}

@Composable
private fun SulogBrowseList(
    listState: LazyListState,
    modifier: Modifier,
    contentPadding: PaddingValues,
    sulogStatus: String,
    isSulogEnabled: Boolean,
    files: List<SulogFile>,
    selectedFilePath: String?,
    entries: List<SulogEntry>,
    errorMessage: String?,
    onEnableSulog: () -> Unit,
    onSelectFile: (String) -> Unit,
    onEntryClick: (SulogEntry) -> Unit,
) {
    val fileSelector = remember(files, selectedFilePath) { buildSulogFileSelector(files, selectedFilePath) }
    LazyColumn(
        state = listState,
        modifier = modifier,
        contentPadding = contentPadding,
        overscrollEffect = null,
    ) {
        item {
            SulogStatusSection(sulogStatus, isSulogEnabled, onEnableSulog)
        }

        item {
            Card(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 12.dp)
                    .padding(bottom = 12.dp),
            ) {
                GlassDropdownPreference(
                    backdrop = LocalPageBackdrop.current,
                    title = stringResource(R.string.sulog_log_files),
                    items = fileSelector.items,
                    enabled = fileSelector.items.isNotEmpty(),
                    selectedIndex = fileSelector.selectedIndex,
                    onSelectedIndexChange = { index ->
                        files.getOrNull(index)?.let { file -> onSelectFile(file.path) }
                    },
                )
            }
        }

        sulogEntriesSection(entries, errorMessage, onEntryClick)

        item {
            Spacer(
                Modifier.height(
                    WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() +
                        WindowInsets.captionBar.asPaddingValues().calculateBottomPadding()
                )
            )
        }
    }
}

@Composable
private fun SulogStatusSection(
    sulogStatus: String,
    isSulogEnabled: Boolean,
    onEnableSulog: () -> Unit,
) {
    // Skip entirely when no banner is shown; an empty Row would still take up
    // its bottom padding above the file selector.
    val showBanner = when (sulogStatus) {
        "unsupported", "managed", "forced" -> true
        "supported" -> !isSulogEnabled
        else -> false
    }
    if (!showBanner) return

    Row(
        modifier = Modifier
            .padding(horizontal = 12.dp)
            .padding(bottom = 12.dp),
    ) {
        when (sulogStatus) {
            "unsupported" -> {
                WarningCard(
                    message = stringResource(R.string.sulog_unsupported_title),
                )
            }

            "managed" -> {
                WarningCard(
                    message = stringResource(R.string.feature_status_managed_summary),
                )
            }

            "forced" -> {
                WarningCard(
                    message = stringResource(R.string.feature_status_forced_summary),
                )
            }

            "supported" -> {
                WarningCard(
                    message = stringResource(R.string.sulog_disabled_title),
                    action = {
                        TextButton(
                            text = stringResource(R.string.sulog_enable_action),
                            onClick = onEnableSulog,
                            minHeight = 28.dp,
                            cornerRadius = 50.dp,
                            insideMargin = PaddingValues(horizontal = 16.dp, vertical = 6.dp),
                            colors = ButtonDefaults.textButtonColors(
                                color = if (isDynamicColor) colorScheme.onErrorContainer else colorScheme.error,
                                textColor = colorScheme.onError,
                            ),
                        )
                    },
                )
            }

            else -> Unit
        }
    }
}

private fun LazyListScope.sulogEntriesSection(
    entries: List<SulogEntry>,
    errorMessage: String?,
    onEntryClick: (SulogEntry) -> Unit,
) {
    when {
        errorMessage != null -> item {
            SulogMessageCard(
                modifier = Modifier.fillParentMaxSize(),
                title = stringResource(R.string.sulog_failed_to_load),
                summary = errorMessage,
            )
        }

        else -> itemsIndexed(entries, key = { index, entry -> "$index-${entry.key}" }) { index, entry ->
            SulogEntryCard(
                entry = entry,
                onClick = { onEntryClick(entry) },
            )
        }
    }
}

@Composable
private fun SulogEntryCard(
    entry: SulogEntry,
    onClick: () -> Unit,
) {
    Card(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp)
            .padding(bottom = 12.dp),
        onClick = onClick,
        showIndication = true,
        insideMargin = PaddingValues(16.dp),
    ) {
        val layoutDirection = LocalLayoutDirection.current
        Row(
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(
                    text = sulogEntryTitle(entry),
                    modifier = Modifier.basicMarquee(),
                    fontWeight = FontWeight(550),
                    color = colorScheme.onSurface,
                    maxLines = 1,
                    softWrap = false,
                )
                sulogEntryDescription(entry)?.let {
                    Text(
                        text = it,
                        fontSize = 12.sp,
                        color = colorScheme.onSurfaceVariantSummary,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                entry.timestampText?.let {
                    Text(
                        text = it,
                        modifier = Modifier.basicMarquee(),
                        fontSize = 12.sp,
                        fontWeight = FontWeight(550),
                        color = colorScheme.onSurfaceVariantSummary,
                        maxLines = 1,
                        softWrap = false,
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    val colors = listOf(
                        colorScheme.primary to colorScheme.onPrimary,
                        colorScheme.secondaryContainer to colorScheme.onSecondaryContainer,
                        colorScheme.tertiaryContainer to colorScheme.onTertiaryContainer,
                    )
                    sulogEntrySummaryTags(entry).forEachIndexed { index, tag ->
                        val (bg, fg) = colors.getOrElse(index) { colors.last() }
                        StatusTag(label = tag, backgroundColor = bg, contentColor = fg)
                    }
                }
            }
            sulogEntryStatus(entry)?.let {
                Text(
                    text = it,
                    color = colorScheme.onSurfaceVariantActions,
                    fontSize = 12.sp,
                    fontWeight = FontWeight(550),
                    maxLines = 1,
                    softWrap = false,
                    modifier = Modifier.padding(start = 16.dp)
                )
            }
            Image(
                modifier = Modifier
                    .graphicsLayer {
                        if (layoutDirection == LayoutDirection.Rtl) scaleX = -1f
                    }
                    .padding(start = 8.dp)
                    .size(width = 10.dp, height = 16.dp),
                imageVector = MiuixIcons.Symbol.ChevronForward.toImageVector(),
                contentDescription = null,
                colorFilter = ColorFilter.tint(colorScheme.onSurfaceVariantActions),
            )
        }
    }
}

@Composable
private fun SulogMessageCard(
    modifier: Modifier,
    title: String,
    summary: String?,
) {
    Box(
        modifier = modifier,
        contentAlignment = Alignment.Center
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text(
                text = title,
                fontSize = 17.sp,
                fontWeight = FontWeight(550),
                color = colorScheme.onSurfaceVariantSummary,
            )
            if (summary != null) {
                Text(
                    text = summary,
                    fontSize = 14.sp,
                    color = colorScheme.onSurfaceVariantSummary,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun SulogDetailDialog(
    show: Boolean,
    entry: SulogEntry?,
    onDismiss: () -> Unit,
) {
    var lastEntry by remember { mutableStateOf(entry) }
    if (entry != null) lastEntry = entry
    val displayEntry = lastEntry ?: return
    GlassDialog(
        backdrop = LocalPageBackdrop.current,
        show = show,
        title = sulogEntryTitle(displayEntry),
        onDismissRequest = onDismiss,
        content = {
            Column {
                SelectionContainer(
                    modifier = Modifier
                        .weight(1f, fill = false)
                        .verticalScroll(rememberScrollState()),
                ) {
                    Text(
                        text = sulogEntryDetailText(displayEntry),
                        fontSize = 14.sp,
                        fontFamily = FontFamily.Monospace,
                    )
                }
                Spacer(Modifier.height(12.dp))
                GlassDialogButton(
                    modifier = Modifier.fillMaxWidth(),
                    onClick = onDismiss,
                    role = GlassDialogButtonRole.Primary,
                ) {
                    Text(stringResource(android.R.string.ok), style = MiuixTheme.textStyles.button)
                }
            }
        },
    )
}
