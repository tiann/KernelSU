package me.weishu.kernelsu.ui.component.material

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.ExpandedFullScreenContainedSearchBar
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SearchBar
import androidx.compose.material3.SearchBarDefaults
import androidx.compose.material3.SearchBarValue
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.rememberContainedSearchBarState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.dp
import com.itos.coui.backdrop.couiBackdrop
import com.itos.coui.backdrop.CouiBackdrop
import com.itos.coui.backdrop.rememberCouiBackdrop
import com.itos.coui.menu.ProvideCouiMenuBackdrop
import com.itos.coui.search.SearchBar as CouiSearchBar
import com.itos.coui.search.rememberCouiSearchBarState
import com.itos.coui.theme.CouiTheme
import com.itos.coui.text.CouiTextKind
import com.itos.coui.text.rememberCouiTextStyle
import com.itos.coui.topappbar.CouiCollapsingAppBarDefaults
import com.itos.coui.topappbar.CouiCollapsingAppBarState
import com.itos.coui.topappbar.CouiTopAppBarDefaults
import com.itos.coui.topappbar.TopAppBarSurface
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle
import top.yukonga.miuix.kmp.nav.gesture.WindowNavigationEventBridge
import kotlin.math.roundToInt

@Composable
fun SearchAppBar(
    title: @Composable () -> Unit,
    searchText: String,
    onSearchTextChange: (String) -> Unit,
    onClearClick: () -> Unit,
    snackbarHostState: SnackbarHostState,
    navigationIcon: @Composable (() -> Unit)? = null,
    actions: @Composable (() -> Unit)? = null,
    scrollBehavior: ManagerTopBarScrollBehavior? = null,
    compactCoui: Boolean = false,
    isContentScrolled: () -> Boolean = { false },
    defaultContent: @Composable BoxScope.(topPadding: Dp, bottomPadding: Dp, closeSearch: () -> Unit) -> Unit = { _, _, _ -> },
    searchContent: @Composable BoxScope.(topPadding: Dp, bottomPadding: Dp, closeSearch: () -> Unit) -> Unit = { _, _, _ -> }
) {
    val toolbarBackdrop = LocalManagerCouiBodyBackdrop.current
    if (LocalUiStyle.current == UiStyle.Coui && toolbarBackdrop != null) {
        CouiSearchAppBar(
            title, searchText, onSearchTextChange, onClearClick, snackbarHostState,
            navigationIcon, actions, scrollBehavior, compactCoui, toolbarBackdrop, isContentScrolled, defaultContent, searchContent,
        )
        return
    }
    val keyboardController = LocalSoftwareKeyboardController.current
    val focusManager = LocalFocusManager.current
    val scaledDensity = LocalDensity.current
    val interactionSource = remember { MutableInteractionSource() }

    val scope = rememberCoroutineScope()
    val searchBarState = rememberContainedSearchBarState()
    val textFieldState = rememberTextFieldState()
    val currentQuery = textFieldState.text.toString()
    val latestSearchText by rememberUpdatedState(searchText)
    val isSearchExpanded = searchBarState.currentValue != SearchBarValue.Collapsed || searchBarState.targetValue != SearchBarValue.Collapsed
    var previousSearchBarValue by remember { mutableStateOf(searchBarState.currentValue) }
    var shouldClearOnCollapse by remember { mutableStateOf(true) }
    val clearSearchText: () -> Unit = {
        textFieldState.setTextAndPlaceCursorAtEnd("")
        onClearClick()
    }
    val collapseAndClear: () -> Unit = {
        shouldClearOnCollapse = false
        clearSearchText()
        scope.launch { searchBarState.animateToCollapsed() }
        focusManager.clearFocus()
        keyboardController?.hide()
    }

    DisposableEffect(Unit) {
        onDispose {
            keyboardController?.hide()
        }
    }

    LaunchedEffect(searchText) {
        val current = textFieldState.text.toString()
        if (current != searchText) {
            textFieldState.setTextAndPlaceCursorAtEnd(searchText)
        }
    }

    LaunchedEffect(textFieldState, latestSearchText) {
        snapshotFlow { textFieldState.text.toString() }
            .distinctUntilChanged()
            .collect { value ->
                if (value != latestSearchText) {
                    onSearchTextChange(value)
                }
            }
    }

    LaunchedEffect(searchBarState) {
        snapshotFlow { searchBarState.currentValue }
            .distinctUntilChanged()
            .collect { value ->
                val collapsedFromExpanded =
                    previousSearchBarValue != SearchBarValue.Collapsed && value == SearchBarValue.Collapsed
                previousSearchBarValue = value
                if (collapsedFromExpanded) {
                    if (shouldClearOnCollapse) {
                        clearSearchText()
                    }
                    shouldClearOnCollapse = true
                    focusManager.clearFocus()
                    keyboardController?.hide()
                }
            }
    }

    BackHandler(isSearchExpanded) {
        if (isSearchExpanded) {
            collapseAndClear()
        }
    }

    val inputField: @Composable () -> Unit = {
        CompositionLocalProvider(LocalDensity provides scaledDensity) {
            SearchBarDefaults.InputField(
                textFieldState = textFieldState,
                searchBarState = searchBarState,
                onSearch = {
                    focusManager.clearFocus()
                    keyboardController?.hide()
                },
                leadingIcon = {
                    if (isSearchExpanded) {
                        IconButton(
                            modifier = Modifier.padding(end = 8.dp),
                            onClick = { collapseAndClear() },
                            colors = IconButtonDefaults.iconButtonColors(
                                containerColor = MaterialTheme.colorScheme.surfaceContainerHighest,
                                contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
                            ),
                        ) {
                            Icon(Icons.AutoMirrored.Rounded.ArrowBack, null)
                        }
                    } else {
                        Icon(Icons.Filled.Search, null)
                    }
                },
                trailingIcon = {
                    if (isSearchExpanded && currentQuery.isNotEmpty()) {
                        IconButton(
                            onClick = { clearSearchText() },
                            content = { Icon(Icons.Filled.Close, null) }
                        )
                    }
                },
                interactionSource = interactionSource
            )
        }
    }

    val colors = MaterialTheme.colorScheme
    Surface(color = colors.surfaceContainer) {
        Column(
            modifier = Modifier.fillMaxWidth()
        ) {
            ManagerLargeTopAppBar(
                title = title,
                colors = expressiveTopAppBarColors(),
                navigationIcon = { if (navigationIcon != null) navigationIcon() },
                actions = { if (actions != null) actions() },
                windowInsets = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal),
                scrollBehavior = scrollBehavior
            )

            SearchBar(
                modifier = Modifier
                    .fillMaxWidth()
                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
                    .padding(horizontal = 16.dp)
                    .padding(bottom = 13.dp),

                state = searchBarState,
                inputField = inputField,
                colors = SearchBarDefaults.colors(
                    containerColor = colors.surfaceContainerHighest,
                ),
            )
        }
    }

    ExpandedFullScreenContainedSearchBar(
        state = searchBarState,
        inputField = inputField,
        windowInsets = { SearchBarDefaults.fullScreenWindowInsets.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal) },
        content = {
            WindowNavigationEventBridge()
            val bottomPadding = SearchBarDefaults.fullScreenWindowInsets.asPaddingValues().calculateBottomPadding()
            Box(modifier = Modifier.fillMaxSize()) {
                if (currentQuery.isNotEmpty()) {
                    searchContent(0.dp, bottomPadding, collapseAndClear)
                } else {
                    defaultContent(0.dp, bottomPadding, collapseAndClear)
                }
                Box(
                    Modifier
                        .align(Alignment.BottomCenter)
                        .navigationBarsPadding()
                        .imePadding()
                        .padding(bottom = 16.dp)
                ) {
                    SnackBarHost(hostState = snackbarHostState)
                }
            }
        }
    )
}

@Composable
private fun CouiSearchAppBar(
    title: @Composable () -> Unit,
    searchText: String,
    onSearchTextChange: (String) -> Unit,
    onClearClick: () -> Unit,
    snackbarHostState: SnackbarHostState,
    navigationIcon: @Composable (() -> Unit)?,
    actions: @Composable (() -> Unit)?,
    scrollBehavior: ManagerTopBarScrollBehavior?,
    compact: Boolean,
    toolbarBackdrop: CouiBackdrop,
    isContentScrolled: () -> Boolean,
    defaultContent: @Composable BoxScope.(Dp, Dp, () -> Unit) -> Unit,
    searchContent: @Composable BoxScope.(Dp, Dp, () -> Unit) -> Unit,
) {
    var expanded by rememberSaveable { mutableStateOf(false) }

    val closeSearch: () -> Unit = {
        expanded = false
        onClearClick()
    }
    val searchHint = stringResource(R.string.manager_search_hint)
    val cancelText = stringResource(android.R.string.cancel)
    val clearText = stringResource(R.string.manager_search_clear)
    val horizontalInsets = WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)
    val sharedState = scrollBehavior?.takeIf { it.sharedSearchSurface }?.coui?.state
    val searchGesture = LocalToolbarPagerGestures.current?.toolbarControl() ?: Modifier
    // Keep the fade inside the space before the first card at rest.
    val compactBlurExtension = CompactSearchListSpacing - 2.dp
    val searchField: @Composable () -> Unit = {
        val liftProgress by animateFloatAsState(if (isContentScrolled()) 1f else 0f, label = "searchLift")
        CouiSearchBar(
            modifier = Modifier.fillMaxWidth().windowInsetsPadding(horizontalInsets)
                .then(searchGesture)
                .offset { IntOffset(0, -(4.dp * liftProgress).roundToPx()) }
                .padding(bottom = 4.dp),
            state = rememberCouiSearchBarState(expanded = false),
            query = "",
            onQueryChange = {},
            onExpandedChange = { expanded = it },
            placeholder = searchHint,
            cancelText = cancelText,
            clearDescription = clearText,
            shadowProgress = liftProgress,
            enabled = !expanded,
        )
    }
    if (compact) {
        ManagerCouiCompactHeader(
            backdrop = toolbarBackdrop,
            title = title,
            navigationIcon = { navigationIcon?.invoke() },
            actions = { actions?.invoke() },
            belowTitle = searchField,
        )
    } else if (sharedState != null) {
        val density = LocalDensity.current
        val expandedHeight = CouiTopAppBarDefaults.expandedHeight
        val collapsedHeight = CouiTopAppBarDefaults.collapsedHeight
        TopAppBarSurface(
            modifier = Modifier.fillMaxWidth(),
            backdrop = toolbarBackdrop,
            referenceBlurRadius = with(density) { 30f.toDp() },
            bottomExtension = compactBlurExtension,
            gradientSpeed = 3f,
            topExtension = {
                with(density) {
                    ((expandedHeight.roundToPx() - collapsedHeight.roundToPx()) * sharedState.collapsedFraction).toDp()
                }
            },
        ) {
            Column {
                CouiSearchHeaderTitle(sharedState, title, navigationIcon, actions)
                searchField()
            }
        }
    }

    if (expanded) {
        Dialog(
            onDismissRequest = closeSearch,
            properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
        ) {
            val background = CouiTheme.colorScheme.background
            val backdrop = rememberCouiBackdrop()
            ProvideCouiMenuBackdrop { windowSource ->
                Scaffold(
                    Modifier.fillMaxSize().then(windowSource).background(background)
                        .windowInsetsPadding(horizontalInsets)
                        .imePadding(),
                    topBar = {
                        TopAppBarSurface(
                            modifier = Modifier.fillMaxWidth(),
                            backdrop = backdrop,
                            bottomExtension = compactBlurExtension,
                            gradientColor = background,
                        ) {
                            CouiSearchBar(
                                modifier = Modifier.fillMaxWidth()
                                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top))
                                    .padding(top = 8.dp, bottom = 1.dp),
                                state = rememberCouiSearchBarState(expanded = true),
                                query = searchText,
                                onQueryChange = {
                                    if (it.isEmpty()) onClearClick() else onSearchTextChange(it)
                                },
                                onExpandedChange = { if (!it) closeSearch() },
                                placeholder = searchHint,
                                cancelText = cancelText,
                                clearDescription = clearText,
                            )
                        }
                    },
                    containerColor = background,
                    contentWindowInsets = WindowInsets(0, 0, 0, 0),
                ) { padding ->
                    Box(Modifier.fillMaxSize().couiBackdrop(backdrop).background(background).consumeWindowInsets(padding)) {
                        val bottomPadding = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
                        val topPadding = padding.calculateTopPadding() + CompactSearchListSpacing
                        if (searchText.isNotEmpty()) searchContent(topPadding, bottomPadding, closeSearch)
                        else defaultContent(topPadding, bottomPadding, closeSearch)
                        SnackBarHost(
                            modifier = Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 16.dp),
                            hostState = snackbarHostState,
                        )
                    }
                }
            }
        }
    }
}

private val searchHeaderTitleEasing = CubicBezierEasing(.33f, 0f, .67f, 1f)

@Composable
private fun CouiSearchHeaderTitle(
    state: CouiCollapsingAppBarState,
    title: @Composable () -> Unit,
    navigationIcon: (@Composable () -> Unit)?,
    actions: (@Composable () -> Unit)?,
) {
    val colors = CouiTopAppBarDefaults.colors()
    val compactStyle = CouiTopAppBarDefaults.titleTextStyle()
    val titleStyle = rememberCouiTextStyle(CouiTextKind.HomeTitle).copy(
        fontFamily = compactStyle.fontFamily,
        fontWeight = compactStyle.fontWeight,
    )
    val insets = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)
    // Keep the COUI large title and button placement inside the shared search surface.
    Layout(
        modifier = Modifier.windowInsetsPadding(insets),
        content = {
            CompositionLocalProvider(LocalManagerCouiToolbar provides true) {
                Box {
                    CompositionLocalProvider(LocalContentColor provides colors.navigationIconColor) { navigationIcon?.invoke() }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    CompositionLocalProvider(LocalContentColor provides colors.actionIconColor) { actions?.invoke() }
                }
            }
            Box(Modifier.semantics { heading() }) {
                CompositionLocalProvider(
                    LocalContentColor provides colors.titleColor,
                    LocalTextStyle provides titleStyle,
                    content = title,
                )
            }
        },
    ) { children, constraints ->
        val width = constraints.maxWidth
        val expandedHeight = CouiTopAppBarDefaults.expandedHeight.roundToPx()
        val collapsedHeight = CouiTopAppBarDefaults.collapsedHeight.roundToPx()
        val offset = (expandedHeight - collapsedHeight) * state.collapsedFraction
        val height = constraints.constrainHeight((expandedHeight - offset).roundToInt())
        val buttonRowHeight = minOf(height, collapsedHeight)
        val edge = 12.dp.roundToPx().coerceAtMost(width / 2)
        val gap = 8.dp.roundToPx()
        val available = width - 2 * edge
        val navigation = children[0].measure(Constraints(maxWidth = available, maxHeight = buttonRowHeight))
        val action = children[1].measure(Constraints(maxWidth = available - navigation.width, maxHeight = buttonRowHeight))
        val progress = searchHeaderTitleEasing.transform(state.collapsedFraction)
        val compactScale = compactStyle.fontSize.toPx() / titleStyle.fontSize.toPx()
        val scale = 1f + (compactScale - 1f) * progress
        val arc = .8f * progress * progress * (1f - progress) * (1f - progress)
        val start = CouiCollapsingAppBarDefaults.titleStart.toPx()
        val compactStart = edge + navigation.width + gap
        val titleX = start + (compactStart - start) * (progress + arc)
        val titleWidth = ((width - titleX - edge - action.width - gap).coerceAtLeast(0f) / scale).roundToInt()
        val titleNode = children[2].measure(Constraints(maxWidth = titleWidth, maxHeight = (height / scale).toInt()))
        val expandedTitleY = CouiCollapsingAppBarDefaults.titleOnlyTop.toPx()
        val compactTitleY = (collapsedHeight - titleNode.height * scale) / 2f
        val titleY = expandedTitleY + (compactTitleY - expandedTitleY) * (progress - arc)
        val titleOrigin = TransformOrigin(if (layoutDirection == LayoutDirection.Rtl) 1f else 0f, 0f)
        layout(width, height) {
            navigation.placeRelative(edge, (buttonRowHeight - navigation.height) / 2, zIndex = 1f)
            action.placeRelative(width - edge - action.width, (buttonRowHeight - action.height) / 2, zIndex = 1f)
            titleNode.placeRelativeWithLayer(titleX.roundToInt(), titleY.roundToInt().coerceAtLeast(0)) {
                scaleX = scale
                scaleY = scale
                transformOrigin = titleOrigin
                clip = true
            }
        }
    }
}
