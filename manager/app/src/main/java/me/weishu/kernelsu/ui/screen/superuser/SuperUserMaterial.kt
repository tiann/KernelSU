package me.weishu.kernelsu.ui.screen.superuser

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Sort
import androidx.compose.material.icons.automirrored.outlined.Article
import androidx.compose.material.icons.filled.Remove
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme.colorScheme
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.material3.surfaceColorAtElevation
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.itos.coui.layout.CouiPageDefaults
import com.itos.coui.layout.Divider as CouiDivider
import com.itos.coui.menu.CouiMenuItem
import com.itos.coui.shape.CouiShape
import com.itos.coui.text.CouiTextKind
import com.itos.coui.text.rememberCouiTextStyle
import me.weishu.kernelsu.R
import me.weishu.kernelsu.data.model.AppInfo
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle
import me.weishu.kernelsu.ui.component.AppIconImage
import me.weishu.kernelsu.ui.component.ScrollToTopOnChange
import me.weishu.kernelsu.ui.component.material.CouiItemEdges
import me.weishu.kernelsu.ui.component.material.LocalCouiItemEdges
import me.weishu.kernelsu.ui.component.material.ManagerMoreIcon
import me.weishu.kernelsu.ui.component.material.ManagerPlainListItem
import me.weishu.kernelsu.ui.component.material.ManagerTopBarButton
import me.weishu.kernelsu.ui.component.material.ManagerTopBarMenu
import me.weishu.kernelsu.ui.component.material.ExpressiveScaffold
import me.weishu.kernelsu.ui.component.material.SearchAppBar
import me.weishu.kernelsu.ui.component.material.SegmentedColumn
import me.weishu.kernelsu.ui.component.material.SegmentedItem
import me.weishu.kernelsu.ui.component.material.SegmentedListItem
import me.weishu.kernelsu.ui.component.material.rememberManagerTopBarScrollBehavior
import me.weishu.kernelsu.ui.component.material.rememberManagerOverscrollEffect
import me.weishu.kernelsu.ui.component.material.withoutTopPadding
import me.weishu.kernelsu.ui.component.statustag.StatusTag
import me.weishu.kernelsu.ui.util.ownerNameForUid
import me.weishu.kernelsu.ui.viewmodel.AppSortType

private val SuperUserIconSize = 36.dp
private val SuperUserChildInset = 4.dp
private val SuperUserIconShape = CouiShape(10.dp, 2f)
private val SuperUserDividerStartIndent =
    CouiPageDefaults.rowPadding + SuperUserIconSize + CouiPageDefaults.iconSpacing

@Composable
fun SuperUserPagerMaterial(
    uiState: SuperUserUiState,
    actions: SuperUserActions,
    bottomInnerPadding: Dp,
) {
    val scrollBehavior = rememberManagerTopBarScrollBehavior(sharedSearchSurface = true)
    val useCoui = LocalUiStyle.current == UiStyle.Coui
    val itemArrangement = Arrangement.spacedBy(if (useCoui) 0.dp else 2.dp)
    val searchResultsModifier = Modifier.fillMaxSize().then(
        if (useCoui) Modifier else Modifier.nestedScroll(scrollBehavior.nestedScrollConnection)
    )
    val listState = rememberLazyListState()
    val searchListState = rememberLazyListState()
    val refreshTick = remember { mutableIntStateOf(0) }
    val pullToRefreshState = rememberPullToRefreshState()

    var localSearchText by remember { mutableStateOf(uiState.searchStatus.searchText) }
    LaunchedEffect(uiState.searchStatus.searchText) {
        localSearchText = uiState.searchStatus.searchText
    }

    val haptic = LocalHapticFeedback.current
    val snackbarHostState = remember { SnackbarHostState() }

    ExpressiveScaffold(
        topBarScrollBehavior = scrollBehavior,
        topBar = {
            SearchAppBar(
                snackbarHostState = snackbarHostState,
                title = { Text(stringResource(R.string.superuser)) },
                searchText = localSearchText,
                onSearchTextChange = {
                    localSearchText = it
                    actions.onSearchTextChange(it)
                },
                onClearClick = {
                    localSearchText = ""
                    actions.onClearSearch()
                },
                navigationIcon = {
                    ManagerTopBarButton(onClick = actions.onOpenSulog) {
                        Icon(
                            imageVector = Icons.AutoMirrored.Outlined.Article,
                            contentDescription = stringResource(R.string.settings_sulog)
                        )
                    }
                },
                actions = {
                    var showSortMenu by remember { mutableStateOf(false) }

                    val sortConfig = uiState.sortConfig
                    val sortEntries = listOf(
                        AppSortType.NAME to R.string.sort_by_name,
                        AppSortType.PACKAGE_NAME to R.string.sort_by_package_name,
                        AppSortType.INSTALL_TIME to R.string.sort_by_install_time,
                        AppSortType.UPDATE_TIME to R.string.sort_by_update_time,
                    )
                    ManagerTopBarMenu(
                        expanded = showSortMenu,
                        onExpandedChange = { showSortMenu = it },
                        items = sortEntries.map { (type, resId) ->
                            CouiMenuItem(
                                value = sortConfig.withType(type),
                                text = stringResource(resId),
                                selected = sortConfig.sortType == type,
                            )
                        },
                        trailingGroup = listOf(
                            CouiMenuItem(
                                value = sortConfig.toggleReversed(),
                                text = stringResource(R.string.sort_reverse),
                                checked = sortConfig.reversed,
                            ),
                        ),
                        onItemClick = { config ->
                            haptic.performHapticFeedback(HapticFeedbackType.VirtualKey)
                            actions.onUpdateSortConfig(config)
                            showSortMenu = false
                        },
                        materialSelectionCheck = true,
                    ) {
                        Icon(
                            imageVector = Icons.AutoMirrored.Filled.Sort,
                            contentDescription = stringResource(R.string.menu_sort)
                        )
                    }

                    var showDropdown by remember { mutableStateOf(false) }
                    ManagerTopBarMenu(
                        expanded = showDropdown,
                        onExpandedChange = { showDropdown = it },
                        items = buildList {
                            add(
                                CouiMenuItem(
                                    value = actions.onToggleShowSystemApps,
                                    text = stringResource(R.string.show_system_apps),
                                    checked = uiState.showSystemApps,
                                ),
                            )
                            if (uiState.userIds.size > 1) {
                                add(
                                    CouiMenuItem(
                                        value = actions.onToggleShowOnlyPrimaryUserApps,
                                        text = stringResource(R.string.show_only_primary_user_apps),
                                        checked = uiState.showOnlyPrimaryUserApps,
                                    ),
                                )
                            }
                        },
                        onItemClick = { action ->
                            haptic.performHapticFeedback(HapticFeedbackType.VirtualKey)
                            action()
                            showDropdown = false
                        },
                    ) {
                        ManagerMoreIcon(contentDescription = stringResource(id = R.string.settings))
                    }
                },
                scrollBehavior = scrollBehavior,
                isContentScrolled = { listState.canScrollBackward },
                defaultContent = { topPadding, bottomPadding, closeSearch ->
                    LaunchedEffect(localSearchText) {
                        searchListState.scrollToItem(0)
                    }
                    LazyColumn(
                        state = searchListState,
                        modifier = searchResultsModifier,
                        overscrollEffect = rememberManagerOverscrollEffect(),
                        verticalArrangement = itemArrangement,
                        contentPadding = PaddingValues(
                            start = 16.dp,
                            end = 16.dp,
                            top = topPadding,
                            bottom = 16.dp + bottomPadding
                        ),
                    ) {
                        if (uiState.recentlyInstalledResults.isNotEmpty()) {
                            item {
                                SegmentedColumn(
                                    title = stringResource(R.string.recently_installed),
                                    couiDividerStartIndent = SuperUserDividerStartIndent,
                                    content = uiState.recentlyInstalledResults.map { group ->
                                        @Composable {
                                            SearchGroupItem(
                                                group = group,
                                                closeSearch = closeSearch,
                                                onOpenProfile = actions.onOpenProfile,
                                            )
                                        }
                                    }
                                )
                            }
                        }
                    }
                },
                searchContent = { topPadding, bottomPadding, closeSearch ->
                    LaunchedEffect(localSearchText) {
                        searchListState.scrollToItem(0)
                    }
                    LazyColumn(
                        state = searchListState,
                        modifier = searchResultsModifier,
                        overscrollEffect = rememberManagerOverscrollEffect(),
                        verticalArrangement = itemArrangement,
                        contentPadding = PaddingValues(
                            start = 16.dp,
                            end = 16.dp,
                            top = topPadding,
                            bottom = 16.dp + bottomPadding
                        ),
                    ) {
                        itemsIndexed(uiState.searchResults, key = { _, item -> item.uid }) { index, group ->
                            SegmentedItem(index = index, count = uiState.searchResults.size) {
                                if (useCoui && index > 0) CouiDivider(startIndent = SuperUserDividerStartIndent)
                                SearchGroupItem(
                                    group = group,
                                    closeSearch = closeSearch,
                                    onOpenProfile = actions.onOpenProfile,
                                )
                            }
                        }
                    }
                }
            )
        },
        contentWindowInsets = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)
    ) { innerPadding ->
        val listTopPadding = if (useCoui) innerPadding.calculateTopPadding() else 0.dp
        PullToRefreshBox(
            modifier = Modifier
                .fillMaxSize()
                .padding(if (useCoui) innerPadding.withoutTopPadding() else innerPadding),
            isRefreshing = uiState.isRefreshing,
            onRefresh = {
                haptic.performHapticFeedback(HapticFeedbackType.VirtualKey)
                actions.onRefresh()
                refreshTick.intValue++
            },
            state = pullToRefreshState,
            indicator = {
                PullToRefreshDefaults.LoadingIndicator(
                    modifier = Modifier.align(Alignment.TopCenter).padding(top = listTopPadding),
                    isRefreshing = uiState.isRefreshing,
                    state = pullToRefreshState,
                )
            },
        ) {
            val expandedSearchUids = remember { mutableStateOf(setOf<Int>()) }

            val latestGroupedApps = rememberUpdatedState(uiState.groupedApps)
            val latestRefreshing = rememberUpdatedState(uiState.isRefreshing)
            ScrollToTopOnChange(
                listState,
                uiState.sortConfig,
                uiState.showSystemApps,
                uiState.showOnlyPrimaryUserApps,
                refreshTick.intValue,
                isBusy = { latestRefreshing.value },
            ) { latestGroupedApps.value }

            LazyColumn(
                state = listState,
                overscrollEffect = rememberManagerOverscrollEffect(),
                modifier = Modifier
                    .fillMaxSize()
                    .nestedScroll(scrollBehavior.nestedScrollConnection),
                verticalArrangement = itemArrangement,
                contentPadding = PaddingValues(
                    start = 16.dp,
                    end = 16.dp,
                    top = listTopPadding,
                    bottom = 16.dp + bottomInnerPadding
                ),
            ) {
                itemsIndexed(uiState.groupedApps, key = { _, item -> item.uid }) { index, group ->
                    val expanded = expandedSearchUids.value.contains(group.uid)
                    val onToggleExpand = {
                        if (group.apps.size > 1) {
                            expandedSearchUids.value = if (expandedSearchUids.value.contains(group.uid)) {
                                expandedSearchUids.value - group.uid
                            } else {
                                expandedSearchUids.value + group.uid
                            }
                        }
                    }
                    SegmentedItem(index = index, count = uiState.groupedApps.size) {
                        if (useCoui && index > 0) CouiDivider(startIndent = SuperUserDividerStartIndent)
                        SuperUserGroupRows(
                            group = group,
                            selected = expanded,
                            showChildren = expanded && group.apps.size > 1,
                            onToggleExpand = onToggleExpand,
                        ) {
                            actions.onOpenProfile(group)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SearchGroupItem(
    group: GroupedApps,
    closeSearch: () -> Unit,
    onOpenProfile: (GroupedApps) -> Unit,
) {
    SuperUserGroupRows(
        group = group,
        selected = false,
        showChildren = group.apps.size > 1,
        onToggleExpand = {},
        highlightMatches = true,
    ) {
        closeSearch()
        onOpenProfile(group)
    }
}

@Composable
private fun SuperUserGroupRows(
    group: GroupedApps,
    selected: Boolean,
    showChildren: Boolean,
    onToggleExpand: () -> Unit,
    highlightMatches: Boolean = false,
    onOpenProfile: () -> Unit,
) {
    val edges = LocalCouiItemEdges.current
    Column {
        CompositionLocalProvider(
            LocalCouiItemEdges provides if (showChildren) edges.copy(bottom = 0.dp) else edges,
        ) {
            GroupItem(group, selected, onToggleExpand, onOpenProfile)
        }
        AnimatedVisibility(
            visible = showChildren,
            enter = expandVertically() + fadeIn(),
            exit = shrinkVertically() + fadeOut()
        ) {
            Column {
                group.apps.forEachIndexed { index, app ->
                    val bottom = if (showChildren && index == group.apps.lastIndex) edges.bottom else 0.dp
                    CompositionLocalProvider(LocalCouiItemEdges provides CouiItemEdges(bottom = bottom)) {
                        SimpleAppItem(
                            app = app,
                            matched = highlightMatches && group.matchedIdentifiers.contains(app.displayIdentifier),
                            onNavigate = onOpenProfile,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun SimpleAppItem(
    app: AppInfo,
    matched: Boolean = false,
    onNavigate: () -> Unit,
) {
    val useCoui = LocalUiStyle.current == UiStyle.Coui
    if (useCoui) CouiDivider(startIndent = SuperUserDividerStartIndent)
    ManagerPlainListItem(
        onClick = onNavigate,
        modifier = Modifier.padding(horizontal = SuperUserChildInset),
        colors = ListItemDefaults.colors(
            containerColor = when {
                matched -> colorScheme.secondaryContainer
                useCoui -> Color.Transparent
                else -> colorScheme.surfaceColorAtElevation(3.dp)
            },
        ),
        content = { AppListText(app.label, CouiTextKind.ItemTitle) },
        supportingContent = { AppListText(app.displayIdentifier, CouiTextKind.ItemSummary) },
        leadingContent = {
            AppIconImage(
                packageInfo = app.packageInfo,
                label = app.label,
                withShadow = false,
                modifier = if (useCoui) {
                    Modifier.size(SuperUserIconSize - SuperUserChildInset).clip(SuperUserIconShape)
                } else {
                    Modifier.size(40.dp).padding(start = 4.dp)
                },
            )
        },
        trailingContent = {
            Icon(
                Icons.Filled.Remove,
                contentDescription = null,
                modifier = Modifier.padding(end = 4.dp)
            )
        }
    )
}

@Composable
private fun AppListText(text: String, kind: CouiTextKind) {
    val originalStyle = LocalTextStyle.current
    if (LocalUiStyle.current != UiStyle.Coui) {
        Text(text, overflow = TextOverflow.Ellipsis, maxLines = 1)
        return
    }

    val measurer = rememberTextMeasurer()
    Text(
        text = text,
        modifier = Modifier.layout { measurable, constraints ->
            val line = measurable.measure(constraints)
            val originalHeight = measurer.measure(
                text, style = originalStyle, overflow = TextOverflow.Ellipsis, maxLines = 1, constraints = constraints,
            ).size.height
            layout(line.width, originalHeight) {
                // Keep the row's height and anchor both lines to the standard gap between them.
                val y = if (kind == CouiTextKind.ItemTitle) originalHeight - line.height else 0
                line.placeRelative(0, y)
            }
        },
        style = rememberCouiTextStyle(kind),
        overflow = TextOverflow.Ellipsis,
        maxLines = 1,
    )
}

@Composable
private fun GroupItem(
    group: GroupedApps,
    selected: Boolean,
    onToggleExpand: () -> Unit,
    onClickPrimary: () -> Unit,
) {
    val colors = colorScheme
    val userId = group.uid / 100000
    val tags = buildList {
        if (group.anyAllowSu) add(StatusMeta("ROOT", colors.primary, colors.onPrimary))
        if (group.shouldUmount) add(StatusMeta("UMOUNT", colors.tertiaryContainer, colors.onTertiaryContainer))
        if (group.anyCustom) add(StatusMeta("CUSTOM", colors.secondaryContainer, colors.onSecondaryContainer))
        if (userId != 0) add(StatusMeta("USER $userId", colors.tertiary, colors.onTertiary))
    }
    val summaryText = if (group.apps.size > 1) {
        stringResource(R.string.group_contains_apps, group.apps.size)
    } else {
        group.primary.displayIdentifier
    }
    SegmentedListItem(
        selected = selected,
        onClick = onClickPrimary,
        onLongClick = if (group.apps.size > 1) onToggleExpand else null,
        headlineContent = {
            Text(
                text = if (group.apps.size > 1) ownerNameForUid(group.uid) else group.primary.label,
                overflow = TextOverflow.Ellipsis,
                maxLines = 1
            )
        },
        supportingContent = {
            Text(
                text = summaryText,
                color = colors.onSurfaceVariant,
                overflow = TextOverflow.Ellipsis,
                maxLines = 1
            )
        },
        trailingContent = {
            if (tags.isNotEmpty()) {
                Column(
                    horizontalAlignment = Alignment.End,
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    tags.forEach { tag ->
                        StatusTag(
                            label = tag.label,
                            backgroundColor = tag.bg,
                            contentColor = tag.fg
                        )
                    }
                }
            }
        },
        leadingContent = {
            AppIconImage(
                packageInfo = group.primary.packageInfo,
                label = group.primary.label,
                withShadow = false,
                modifier = if (LocalUiStyle.current == UiStyle.Coui) {
                    Modifier.size(SuperUserIconSize).clip(SuperUserIconShape)
                } else {
                    Modifier.size(48.dp)
                },
            )
        },
    )
}
