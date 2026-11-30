package me.weishu.kernelsu.ui.component.bottombar

import android.os.Build
import android.util.Log
import androidx.annotation.RequiresApi
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.tappableElement
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Extension
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Shield
import androidx.compose.material.icons.outlined.Extension
import androidx.compose.material.icons.outlined.Home
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.outlined.Shield
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationItemColors
import androidx.compose.material3.ShortNavigationBar
import androidx.compose.material3.ShortNavigationBarItem
import androidx.compose.material3.ShortNavigationBarItemDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.toSize
import com.itos.coui.backdrop.CouiBackdrop
import com.itos.coui.effect.CouiFloatingRenderer
import com.itos.coui.effect.CouiFloatingSurface
import com.itos.coui.effect.LocalCouiContourGlowEnabled
import com.itos.coui.effect.SpotlightPreset
import com.itos.coui.effect.couiButtonFeedback
import com.itos.coui.effect.couiFloatingSurface
import com.itos.coui.effect.couiNavigationFeedback
import com.itos.coui.effect.rememberCouiSpotlight
import com.itos.coui.motion.couiPressMotion
import com.itos.coui.motion.couiTouchMotion
import com.itos.coui.motion.rememberCouiPressMotion
import com.itos.coui.motion.rememberCouiTouchMotion
import com.itos.coui.navigation.CouiNavigationBarDefaults
import com.itos.coui.shape.CouiCapsuleShape
import com.itos.coui.theme.CouiTheme
import me.weishu.kernelsu.Natives
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalMainPagerState
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle
import me.weishu.kernelsu.ui.component.material.LocalManagerCouiBodyBackdrop

@Composable
fun BottomBarMaterial(navigationBadge: NavigationBadgeState) {
    val fullFeatured = Natives.isFullFeatured()
    if (!fullFeatured) return

    val mainPagerState = LocalMainPagerState.current

    if (LocalUiStyle.current == UiStyle.Coui) {
        CouiBottomNavigation(
            items = listOf(
                Triple(
                    R.string.home,
                    ImageVector.vectorResource(R.drawable.manager_coui_home),
                    ImageVector.vectorResource(R.drawable.manager_coui_home_outline),
                ),
                Triple(
                    R.string.superuser,
                    ImageVector.vectorResource(R.drawable.manager_coui_superuser),
                    ImageVector.vectorResource(R.drawable.manager_coui_superuser_outline),
                ),
                Triple(
                    R.string.module,
                    ImageVector.vectorResource(R.drawable.manager_coui_module),
                    ImageVector.vectorResource(R.drawable.manager_coui_module_outline),
                ),
                Triple(
                    R.string.settings,
                    ImageVector.vectorResource(R.drawable.manager_coui_settings),
                    ImageVector.vectorResource(R.drawable.manager_coui_settings_outline),
                ),
            ),
            badges = navigationBadge,
        )
        return
    }

    val items = listOf(
        Triple(R.string.home, Icons.Filled.Home, Icons.Outlined.Home),
        Triple(R.string.superuser, Icons.Filled.Shield, Icons.Outlined.Shield),
        Triple(R.string.module, Icons.Filled.Extension, Icons.Outlined.Extension),
        Triple(R.string.settings, Icons.Filled.Settings, Icons.Outlined.Settings)
    )

    val itemColors = ShortNavigationBarItemDefaults.colors()
    ShortNavigationBar(
        containerColor = MaterialTheme.colorScheme.surfaceContainer,
        windowInsets = WindowInsets.systemBars.union(WindowInsets.displayCutout).only(
            WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom
        )
    ) {
        items.forEachIndexed { index, (label, selectedIcon, unselectedIcon) ->
            val selected = mainPagerState.selectedPage == index
            ShortNavigationBarItem(
                selected = selected,
                colors = itemColors,
                onClick = {
                    if (!selected) {
                        mainPagerState.animateToPage(index)
                    }
                },
                icon = {
                    NavigationIconWithBadge(
                        icon = if (selected) selectedIcon else unselectedIcon,
                        contentDescription = stringResource(label),
                        badge = badgeFor(index, navigationBadge),
                    )
                },
                label = {
                    Text(
                        stringResource(label),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            )
        }
    }
}

@Composable
private fun CouiBottomNavigation(
    items: List<Triple<Int, ImageVector, ImageVector>>,
    badges: NavigationBadgeState,
) {
    val pager = LocalMainPagerState.current
    val backdrop = LocalManagerCouiBodyBackdrop.current
    if (Build.VERSION.SDK_INT >= 34 && backdrop != null) {
        val renderer = remember {
            runCatching { CouiFloatingRenderer.standalone() }.getOrElse { error ->
                Log.w("CouiBottomNavigation", "Unable to initialize the COUI navigation renderer", error)
                null
            }
        }
        if (renderer != null) {
            CouiNavigationCapsule(items, badges, pager.selectedPage, pager::animateToPage, backdrop, renderer)
            return
        }
    }

    val colors = CouiTheme.colorScheme
    val dark = CouiTheme.isDark
    Row(
        modifier = Modifier.fillMaxWidth()
            .windowInsetsPadding(WindowInsets.systemBars.union(WindowInsets.displayCutout)
                .only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom))
            .padding(horizontal = 16.dp, vertical = 12.dp)
            .clip(CouiCapsuleShape)
            .background(colors.card)
            .selectableGroup()
            .padding(horizontal = 8.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        items.forEachIndexed { index, (label, selectedIcon, unselectedIcon) ->
            val selected = pager.selectedPage == index
            val source = remember { MutableInteractionSource() }
            val foreground = if (selected) colors.onSurface else colors.onSurfaceVariant
            Column(
                modifier = Modifier.weight(1f)
                    .heightIn(min = 48.dp)
                    .clip(CouiCapsuleShape)
                    .background(if (selected) colors.onSurface.copy(alpha = 0.10f) else Color.Transparent)
                    .couiButtonFeedback(dark, source)
                    .selectable(selected, source, null, role = Role.Tab, onClick = { pager.animateToPage(index) }),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                CompositionLocalProvider(androidx.compose.material3.LocalContentColor provides foreground) {
                    NavigationIconWithBadge(
                        icon = if (selected) selectedIcon else unselectedIcon,
                        contentDescription = null,
                        badge = badgeFor(index, badges),
                    )
                }
                Text(
                    stringResource(label),
                    style = CouiTheme.typography.label,
                    color = foreground,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@RequiresApi(34)
@Composable
private fun CouiNavigationCapsule(
    items: List<Triple<Int, ImageVector, ImageVector>>,
    badges: NavigationBadgeState,
    selectedIndex: Int,
    onSelection: (Int) -> Unit,
    backdrop: CouiBackdrop,
    renderer: CouiFloatingRenderer,
) {
    val dark = CouiTheme.isDark
    val density = LocalDensity.current
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    val contour = LocalCouiContourGlowEnabled.current
    val style = CouiNavigationBarDefaults.transparentActionStyle(dark)
    val material = style.material.copy(index = 1, extension = with(density) { 4.dp.roundToPx() })
    val shadow = style.shadow.copy(smoothCorner = true)
    val contentLayer = rememberGraphicsLayer()
    val motion = rememberCouiTouchMotion(expanded = true)
    val press = rememberCouiPressMotion()
    val (lightInput, drawLight) = rememberCouiSpotlight(
        interactive = true, preset = SpotlightPreset.OpaqueSmall2, dark = dark, color = material.lightColor,
    )
    var capsuleSize by remember { mutableStateOf(IntSize.Zero) }
    var preview by remember { mutableIntStateOf(-1) }
    val select by rememberUpdatedState(onSelection)
    val bottomMargin = if (WindowInsets.tappableElement.getBottom(density) > 0) 0.dp else 8.dp
    Box(
        modifier = Modifier.fillMaxWidth()
            .windowInsetsPadding(WindowInsets.tappableElement.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom))
            .padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 16.dp + bottomMargin),
        contentAlignment = Alignment.Center,
    ) {
        // Alpha23 reserves width for two accessories and has no badge slot. The single
        // COUI surface records the badge and icon together before applying drag transforms.
        Box(
            Modifier.widthIn(max = 400.dp).fillMaxWidth().height(56.dp)
                .onSizeChanged { capsuleSize = it }
                .couiFloatingSurface(backdrop, renderer, material, shadow, CouiCapsuleShape, contentLayer, contour) {
                    CouiFloatingSurface(
                        bounds = Rect(Offset(motion.translationX.value, motion.translationY.value), capsuleSize.toSize()),
                        scaleX = motion.scaleX.value + press.scale.value - 1f,
                        scaleY = motion.scaleY.value + press.scale.value - 1f,
                    )
                },
        ) {
            val foreground = if (dark) Color.White else Color.Black
            Row(
                Modifier.fillMaxSize()
                    .graphicsLayer {
                        translationX = motion.translationX.value
                        translationY = motion.translationY.value
                        scaleX = motion.scaleX.value + press.scale.value - 1f
                        scaleY = motion.scaleY.value + press.scale.value - 1f
                    }
                    .couiTouchMotion(motion, expanded = true)
                    .couiPressMotion(press)
                    .then(lightInput)
                    .drawWithContent { contentLayer.record { this@drawWithContent.drawContent() } }
                    .drawBehind { drawLight?.invoke(this) }
                    .padding(horizontal = 12.dp)
                    .pointerInput(items.size, rtl) {
                        fun hit(x: Float): Int {
                            val index = (x / size.width * items.size).toInt().coerceIn(items.indices)
                            return if (rtl) items.lastIndex - index else index
                        }
                        detectHorizontalDragGestures(
                            onDragStart = { preview = hit(it.x) },
                            onDragEnd = {
                                if (preview >= 0) select(preview)
                                preview = -1
                            },
                            onDragCancel = { preview = -1 },
                            onHorizontalDrag = { change, _ -> preview = hit(change.position.x) },
                        )
                    }
                    .selectableGroup(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                items.forEachIndexed { index, (label, selectedIcon, unselectedIcon) ->
                    val selected = (if (preview >= 0) preview else selectedIndex) == index
                    val color = foreground.copy(alpha = if (selected) 230f / 255 else 184f / 255)
                    val interaction = remember { MutableInteractionSource() }
                    Column(
                        Modifier.weight(1f).height(48.dp)
                            .couiNavigationFeedback(dark, interaction)
                            .selectable(selected, interaction, null, role = Role.Tab, onClick = { select(index) })
                            .padding(top = 4.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        CompositionLocalProvider(androidx.compose.material3.LocalContentColor provides color) {
                            NavigationIconWithBadge(
                                icon = if (selected) selectedIcon else unselectedIcon,
                                contentDescription = null,
                                badge = badgeFor(index, badges),
                            )
                        }
                        Text(
                            stringResource(label), color = color, fontSize = 10.sp, lineHeight = 12.sp,
                            fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.padding(top = 2.dp),
                        )
                    }
                }
            }
        }
    }
}

@Composable
internal fun NavigationItemColors.withCouiColors(): NavigationItemColors {
    if (LocalUiStyle.current != UiStyle.Coui) return this

    val colors = MaterialTheme.colorScheme
    val selected = colors.onSurface
    val unselected = selected.copy(alpha = 0.72f)
    return copy(
        selectedIconColor = selected,
        selectedTextColorTopIconPosition = selected,
        selectedTextColorStartIconPosition = selected,
        selectedIndicatorColor = selected.copy(alpha = 0.12f).compositeOver(colors.surfaceContainer),
        unselectedIconColor = unselected,
        unselectedTextColor = unselected,
    )
}

@Composable
internal fun NavigationIconWithBadge(
    icon: ImageVector,
    contentDescription: String?,
    badge: NavBadge?,
) {
    if (badge != null) {
        BadgedBox(
            badge = { NavigationCountBadge(badge) },
        ) {
            Icon(icon, contentDescription)
        }
    } else {
        Icon(icon, contentDescription)
    }
}

@Composable
private fun NavigationCountBadge(badge: NavBadge) {
    when (badge.tone) {
        BadgeTone.Alert -> Badge {
            Text(badge.count.toString())
        }
        BadgeTone.Accent -> Badge(
            containerColor = MaterialTheme.colorScheme.primary,
            contentColor = MaterialTheme.colorScheme.onPrimary,
        ) {
            Text(badge.count.toString())
        }
    }
}
