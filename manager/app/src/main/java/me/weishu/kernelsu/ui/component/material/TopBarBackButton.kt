package me.weishu.kernelsu.ui.component.material

import android.os.Build
import android.util.Log
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonColors
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.itos.coui.effect.CouiFloatingRenderer
import com.itos.coui.effect.LocalCouiContourGlowEnabled
import com.itos.coui.effect.couiButtonFeedback
import com.itos.coui.theme.CouiTheme
import com.itos.coui.topappbar.CouiTopAppBarButtonDefaults
import com.itos.coui.topappbar.CouiToolbarStyle
import com.itos.coui.topappbar.TopAppBarButton
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle

internal val LocalManagerCouiToolbar = staticCompositionLocalOf { false }
internal val ManagerTopBarIconSize = 22.dp

@Composable
fun ManagerTopBarButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    colors: IconButtonColors = IconButtonDefaults.iconButtonColors(),
    couiStyle: CouiToolbarStyle? = null,
    iconSize: Dp = ManagerTopBarIconSize,
    content: @Composable () -> Unit,
) {
    if (LocalUiStyle.current != UiStyle.Coui) {
        IconButton(onClick = onClick, modifier = modifier, enabled = enabled, colors = colors, content = content)
        return
    }
    val buttonModifier = modifier.then(LocalToolbarPagerGestures.current?.toolbarControl() ?: Modifier)
    val icon: @Composable () -> Unit = {
        Box(Modifier.size(iconSize), contentAlignment = Alignment.Center, content = { content() })
    }
    if (Build.VERSION.SDK_INT >= 34 && LocalManagerCouiToolbar.current) {
        val renderer = remember {
            runCatching { CouiFloatingRenderer.standalone() }.getOrElse { error ->
                Log.w("ManagerTopBarButton", "Unable to initialize the COUI toolbar renderer", error)
                null
            }
        }
        if (renderer != null) {
            TopAppBarButton(
                modifier = buttonModifier,
                onClick = onClick,
                enabled = enabled,
                renderer = renderer,
                style = couiStyle ?: CouiTopAppBarButtonDefaults.style(),
            ) {
                icon()
            }
            return
        }
    }

    val source = remember { MutableInteractionSource() }
    val theme = CouiTheme.colorScheme
    Box(
        modifier = buttonModifier.size(48.dp).clickable(source, null, enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier.size(40.dp).clip(CircleShape).background(theme.container)
                .couiButtonFeedback(CouiTheme.isDark, source, enabled),
            contentAlignment = Alignment.Center,
        ) {
            CompositionLocalProvider(
                LocalContentColor provides if (enabled) theme.onSurface else theme.onSurface.copy(alpha = 0.38f),
                content = icon,
            )
        }
    }
}

@Composable
fun TopBarBackButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    contentDescription: String? = null,
) {
    val coui = LocalUiStyle.current == UiStyle.Coui
    if (coui) {
        val dark = CouiTheme.isDark
        val density = LocalDensity.current.density
        val contour = LocalCouiContourGlowEnabled.current
        val tint = CouiTheme.materialTintFor(dark)
        val style = CouiTopAppBarButtonDefaults.style(dark).copy(
            material = { CouiTopAppBarButtonDefaults.systemMaterial(dark, it).copy(themeTint = tint) },
            shadow = { CouiTopAppBarButtonDefaults.shadow(dark, it, density, contour, alphaScale = 1f) },
        )
        ManagerTopBarButton(onClick = onClick, modifier = modifier, couiStyle = style) {
            Icon(painterResource(R.drawable.manager_coui_back), contentDescription)
        }
        return
    }
    ManagerTopBarButton(
        modifier = modifier.padding(horizontal = 10.dp),
        onClick = onClick,
        colors = IconButtonDefaults.iconButtonColors(
            containerColor = MaterialTheme.colorScheme.surfaceContainerHighest,
            contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
        ),
    ) {
        Icon(
            imageVector = Icons.AutoMirrored.Rounded.ArrowBack,
            contentDescription = contentDescription,
        )
    }
}
