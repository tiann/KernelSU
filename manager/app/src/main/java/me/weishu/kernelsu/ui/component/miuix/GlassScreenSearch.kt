package me.weishu.kernelsu.ui.component.miuix

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.updateTransition
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.isOutOfBounds
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChangedIgnoreConsumed
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.SoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.dp
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import me.weishu.kernelsu.ui.component.moveFocusOnTab
import me.weishu.kernelsu.ui.theme.LocalEnableBlur
import me.weishu.kernelsu.ui.util.rememberBlurBackdrop
import top.yukonga.miuix.kmp.basic.Icon
import top.yukonga.miuix.kmp.basic.IconButton
import top.yukonga.miuix.kmp.basic.SearchClearButton
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.blur.Backdrop
import top.yukonga.miuix.kmp.blur.BlendColorEntry
import top.yukonga.miuix.kmp.blur.BlurDefaults
import top.yukonga.miuix.kmp.blur.ProgressiveBlur
import top.yukonga.miuix.kmp.blur.layerBackdrop
import top.yukonga.miuix.kmp.blur.progressiveTextureBlur
import top.yukonga.miuix.kmp.glass.GlassSearchOverlayDefaults
import top.yukonga.miuix.kmp.glass.GlassTopAppBarDefaults
import top.yukonga.miuix.kmp.glass.glass
import top.yukonga.miuix.kmp.glass.glassShadow
import top.yukonga.miuix.kmp.icon.MiuixIcons
import top.yukonga.miuix.kmp.icon.symbol.Close1
import top.yukonga.miuix.kmp.icon.symbol.Search
import top.yukonga.miuix.kmp.material.GlassCapsule
import top.yukonga.miuix.kmp.material.GlassShape
import top.yukonga.miuix.kmp.squircle.rememberSquircleShape
import top.yukonga.miuix.kmp.symbol.toImageVector
import top.yukonga.miuix.kmp.theme.MiuixTheme
import kotlin.math.abs

private val SearchBandGradient = ProgressiveBlur.Top.copy(curve = 0.5f)

// Keep IME edits and selection local; the screen owns the query used to filter results.
@Composable
internal fun GlassScreenSearch(
    expanded: Boolean,
    routeActive: Boolean,
    query: String,
    onQueryChange: (String) -> Unit,
    onDismiss: () -> Unit,
    onExitFinished: () -> Unit,
    label: String,
    topInsets: WindowInsets,
    bottomInsets: WindowInsets,
    horizontalInsets: Modifier,
    searchPadding: PaddingValues,
    searchTopPadding: () -> Dp,
    focusRequester: FocusRequester,
    scrollOffset: () -> Float,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val transition = updateTransition(expanded, label = "screenSearch")
    val progress = transition.animateFloat(
        transitionSpec = { tween(400, easing = CubicBezierEasing(0.2f, 0.8f, 0.2f, 1f)) },
        label = "screenSearchProgress",
    ) { if (it) 1f else 0f }
    val active by remember(progress) { derivedStateOf { progress.value > 1f / 255f } }
    if (!expanded && !active) {
        LaunchedEffect(Unit) { onExitFinished() }
        return
    }

    val input = remember { TextFieldState(query, TextRange(query.length)) }
    val currentQuery by rememberUpdatedState(query)
    val updateQuery by rememberUpdatedState(onQueryChange)
    val keyboard = LocalSoftwareKeyboardController.current
    val dismiss = {
        keyboard?.hide()
        onDismiss()
    }
    val interactive = expanded && routeActive
    LaunchedEffect(expanded) {
        if (expanded) {
            snapshotFlow { input.text.toString() }.collect { text ->
                if (text != currentQuery) updateQuery(text)
            }
        }
    }
    NavigationBackHandler(
        state = rememberNavigationEventState(currentInfo = NavigationEventInfo.None),
        isBackEnabled = interactive,
        onBackCompleted = dismiss,
    )

    val colors = MiuixTheme.colorScheme
    val backdrop = rememberBlurBackdrop(LocalEnableBlur.current)
    val density = LocalDensity.current
    val threshold = with(density) { (GlassSearchOverlayDefaults.VerticalPadding + 6.dp).toPx() }
    val currentOffset by rememberUpdatedState(scrollOffset)
    val hasOverlap by remember(threshold) { derivedStateOf { currentOffset() > threshold } }
    val bandVisible by remember { derivedStateOf { currentOffset() > 0f } }
    val pillAlpha = animateFloatAsState(if (expanded && hasOverlap) 1f else 0f, tween(450, easing = LinearEasing), label = "searchPillMaterial")
    val barHeight = GlassSearchOverlayDefaults.BarHeight
    val pillShape = rememberSquircleShape(GlassCapsule)
    val blendColors = remember(colors.surface) { listOf(BlendColorEntry(colors.surface.copy(alpha = 0.3f))) }

    Box(
        modifier.fillMaxSize()
            .then(
                if (interactive) Modifier
                    .searchGestures(keyboard)
                    .focusProperties { onExit = { cancelFocusChange() } }
                    .focusGroup()
                else Modifier
            )
            .onPreviewKeyEvent {
                if (interactive && it.key == Key.Escape && it.type == KeyEventType.KeyUp) {
                    dismiss()
                    true
                } else {
                    false
                }
            },
    ) {
        Box(Modifier.fillMaxSize().graphicsLayer { alpha = progress.value }) {
            Column(
                Modifier.fillMaxSize()
                    .then(if (backdrop != null) Modifier.layerBackdrop(backdrop) else Modifier)
                    .background(colors.surface)
                    .windowInsetsPadding(bottomInsets),
            ) { content() }
            Box(
                Modifier.fillMaxWidth()
                    .layout { measurable, constraints ->
                        val height = searchPadding.calculateTopPadding() + GlassSearchOverlayDefaults.ProgressiveBlurOverhang
                        val heightPx = constraints.constrainHeight(height.roundToPx())
                        val placeable = measurable.measure(constraints.copy(minHeight = heightPx, maxHeight = heightPx))
                        layout(placeable.width, heightPx) { placeable.place(0, 0) }
                    }
                    .graphicsLayer {
                        alpha = (currentOffset() / GlassTopAppBarDefaults.ProgressiveBlurRampDistance.toPx()).coerceIn(0f, 1f)
                    }
                    .then(
                        if (backdrop != null) Modifier.progressiveTextureBlur(
                            backdrop = backdrop,
                            shape = RectangleShape,
                            gradient = SearchBandGradient,
                            blurRadius = GlassTopAppBarDefaults.ProgressiveBlurRadius.value,
                            colors = BlurDefaults.blurColors(blendColors = blendColors),
                            enabled = bandVisible,
                        ) else Modifier.drawWithCache {
                            val insetFraction = (topInsets.getTop(this) / size.height.coerceAtLeast(1f)).coerceIn(0f, 0.8f)
                            val fade = Brush.verticalGradient(
                                0f to colors.surface,
                                insetFraction to colors.surface,
                                0.82f to colors.surface.copy(alpha = 0.85f),
                                1f to Color.Transparent,
                            )
                            onDrawBehind { drawRect(fade) }
                        },
                    ),
            )
            Row(
                Modifier.fillMaxWidth()
                    .then(horizontalInsets)
                    .windowInsetsPadding(topInsets)
                    .deferredTopPadding(searchTopPadding)
                    .padding(horizontal = GlassSearchOverlayDefaults.HorizontalPadding, vertical = GlassSearchOverlayDefaults.VerticalPadding)
                    .graphicsLayer { translationY = -topInsets.getTop(this) * (1f - progress.value) },
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                BasicTextField(
                    state = input,
                    modifier = Modifier.weight(1f).height(barHeight).focusRequester(focusRequester).moveFocusOnTab(),
                    enabled = interactive,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    textStyle = MiuixTheme.textStyles.body1.copy(color = colors.onSurface),
                    cursorBrush = SolidColor(colors.primary),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                    onKeyboardAction = { keyboard?.hide() },
                    decorator = { field ->
                        Box(Modifier.fillMaxSize()) {
                            SearchPillBackground(backdrop, pillShape, pillAlpha)
                            Row(
                                Modifier.fillMaxSize().padding(horizontal = 16.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Icon(MiuixIcons.Symbol.Search.toImageVector(), null, Modifier.size(28.dp), tint = colors.onSurfaceContainerHigh)
                                Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                                    if (input.text.isEmpty()) {
                                        Text(label, color = colors.onSurfaceContainerHigh, style = MiuixTheme.textStyles.body1, maxLines = 1, softWrap = false)
                                    }
                                    field()
                                }
                                if (input.text.isNotEmpty() && expanded) {
                                    SearchClearButton(onClick = { if (interactive) { input.clearText(); focusRequester.requestFocus() } }, modifier = Modifier.size(24.dp))
                                }
                            }
                        }
                    },
                )
                Box(Modifier.size(barHeight).graphicsLayer { scaleX = progress.value; scaleY = progress.value }) {
                    SearchPillBackground(backdrop, pillShape, pillAlpha)
                    IconButton(
                        onClick = dismiss,
                        enabled = interactive,
                        modifier = Modifier.matchParentSize().focusProperties { canFocus = interactive },
                        cornerRadius = barHeight / 2,
                        minWidth = barHeight,
                        minHeight = barHeight,
                    ) {
                        Icon(MiuixIcons.Symbol.Close1.toImageVector(), stringResource(android.R.string.cancel), Modifier.size(28.dp), tint = colors.onSurface)
                    }
                }
            }
        }
    }
}

private fun Modifier.searchGestures(keyboard: SoftwareKeyboardController?): Modifier = pointerInput(keyboard) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false)
        val slop = viewConfiguration.touchSlop
        var tap = !down.isConsumed
        var horizontalDrag = false
        while (true) {
            // The Main pass reaches this ancestor after result rows, the list and the text field.
            val change = awaitPointerEvent().changes.singleOrNull() ?: return@awaitEachGesture
            if (!horizontalDrag) {
                val delta = change.position - down.position
                val x = abs(delta.x)
                val y = abs(delta.y)
                if (y > slop && y > x) return@awaitEachGesture
                horizontalDrag = x > slop
            }
            // Navigation checks for consecutive consumed moves before claiming a side swipe.
            if (horizontalDrag && change.pressed && change.positionChangedIgnoreConsumed()) change.consume()
            tap = tap && !horizontalDrag && !change.isConsumed && !change.isOutOfBounds(size, extendedTouchPadding)
            if (!change.pressed) {
                if (tap) keyboard?.hide()
                return@awaitEachGesture
            }
        }
    }
}

@Composable
private fun BoxScope.SearchPillBackground(backdrop: Backdrop?, shape: GlassShape, progress: State<Float>) {
    val showGlass by remember(progress) { derivedStateOf { progress.value > 0.001f } }
    val glassBackdrop = backdrop?.takeIf { showGlass }
    if (glassBackdrop != null) {
        Box(
            Modifier.matchParentSize()
                .graphicsLayer {
                    alpha = progress.value
                    compositingStrategy = CompositingStrategy.ModulateAlpha
                }
                .glassShadow(shape, GlassSearchOverlayDefaults.shadow()),
        )
    }
    Box(Modifier.matchParentSize().background(MiuixTheme.colorScheme.surfaceContainerHigh, shape))
    if (glassBackdrop != null) {
        Box(
            Modifier.matchParentSize()
                .graphicsLayer { alpha = progress.value }
                .glass(
                    backdrop = glassBackdrop,
                    shape = shape,
                    material = GlassSearchOverlayDefaults.material(),
                    stroke = GlassSearchOverlayDefaults.stroke(),
                    shading = false,
                ),
        )
    }
}
