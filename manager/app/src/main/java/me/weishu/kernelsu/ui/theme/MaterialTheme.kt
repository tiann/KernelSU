package me.weishu.kernelsu.ui.theme

import android.app.Activity
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowInsetsControllerCompat
import com.itos.coui.dialog.CouiDialogDefaults
import com.itos.coui.menu.ProvideCouiMenuBackdrop
import com.itos.coui.theme.CouiPresets
import com.itos.coui.theme.CouiTheme
import com.itos.coui.theme.LocalCouiDarkTheme
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle
import me.weishu.kernelsu.ui.webui.MonetColorsProvider

private val couiShapes = Shapes(
    extraSmall = RoundedCornerShape(8.dp),
    small = RoundedCornerShape(12.dp),
    medium = RoundedCornerShape(14.dp),
    large = RoundedCornerShape(18.dp),
    extraLarge = RoundedCornerShape(28.dp),
)

@Composable
fun MaterialKernelSUTheme(
    appSettings: AppSettings,
    content: @Composable () -> Unit
) {
    val context = LocalContext.current
    val systemDarkTheme = isSystemInDarkTheme()
    val darkTheme = appSettings.colorMode.isDark || (appSettings.colorMode.isSystem && systemDarkTheme)
    val useCoui = LocalUiStyle.current == UiStyle.Coui
    val keyColor = if (useCoui) appSettings.couiKeyColor else appSettings.keyColor
    val useNativeCoui = keyColor == null

    val colorScheme = if (keyColor == null) {
        nativeCouiColorScheme(darkTheme)
    } else {
        val palette = rememberKernelSUColorScheme(
            seedColor = if (keyColor == 0) Color.Unspecified else Color(keyColor),
            isDark = darkTheme,
            isAmoled = !useCoui && appSettings.colorMode.isAmoled,
            paletteStyle = appSettings.paletteStyle,
            colorSpec = appSettings.colorSpec,
            useWallpaperRoleSeeds = useCoui,
        )
        if (useCoui) {
            palette.copy(
                background = palette.surfaceContainer,
                surface = palette.surfaceContainer,
            )
        } else {
            palette
        }
    }

    LaunchedEffect(darkTheme) {
        val window = (context as? Activity)?.window ?: return@LaunchedEffect
        WindowInsetsControllerCompat(window, window.decorView).apply {
            isAppearanceLightStatusBars = !darkTheme
            isAppearanceLightNavigationBars = !darkTheme
        }
    }

    val animatedColorScheme = colorScheme.animateAsState()
    val currentContent by rememberUpdatedState(content)
    val themedContent = remember { movableContentOf { currentContent() } }

    MaterialExpressiveTheme(
        colorScheme = animatedColorScheme,
        motionScheme = MotionScheme.expressive(),
        shapes = if (useCoui) couiShapes else null,
        typography = Typography,
        content = {
            MonetColorsProvider.UpdateCss(colorScheme)
            if (useCoui) {
                ProvideCouiMenuBackdrop { windowSource ->
                    Box(Modifier.fillMaxSize().then(windowSource).background(animatedColorScheme.background)) {
                        if (useNativeCoui) {
                            CouiTheme(darkTheme = darkTheme, content = themedContent)
                        } else {
                            CompositionLocalProvider(LocalCouiDarkTheme provides darkTheme, content = themedContent)
                        }
                    }
                }
            } else {
                CompositionLocalProvider(LocalCouiDarkTheme provides darkTheme, content = themedContent)
            }
        }
    )
}

internal fun nativeCouiColorScheme(dark: Boolean): ColorScheme {
    val colors = if (dark) CouiPresets.Dark else CouiPresets.Light
    val inverse = if (dark) CouiPresets.Light else CouiPresets.Dark
    val card = colors.card.compositeOver(colors.background)
    val accentContainer = colors.accent.copy(alpha = 0.12f).compositeOver(card)
    val base = if (dark) darkColorScheme() else lightColorScheme()
    return base.withCouiSurfaces(dark).copy(
        primary = colors.accentOnSurface,
        onPrimary = colors.onAccent,
        primaryContainer = accentContainer,
        onPrimaryContainer = colors.onSurface,
        inversePrimary = inverse.accentOnSurface,
        secondary = colors.onSurfaceVariant,
        onSecondary = colors.surface,
        tertiary = colors.accentOnSurface,
        onTertiary = colors.onAccent,
        tertiaryContainer = accentContainer,
        onTertiaryContainer = colors.onSurface,
        primaryFixed = accentContainer,
        primaryFixedDim = colors.accent,
        onPrimaryFixed = colors.onSurface,
        onPrimaryFixedVariant = colors.onSurfaceVariant,
        secondaryFixed = colors.container,
        secondaryFixedDim = card,
        onSecondaryFixed = colors.onSurface,
        onSecondaryFixedVariant = colors.onSurfaceVariant,
        tertiaryFixed = accentContainer,
        tertiaryFixedDim = colors.accent,
        onTertiaryFixed = colors.onSurface,
        onTertiaryFixedVariant = colors.onSurfaceVariant,
    )
}

private fun ColorScheme.withCouiSurfaces(dark: Boolean): ColorScheme {
    val colors = if (dark) CouiPresets.Dark else CouiPresets.Light
    val inverse = if (dark) CouiPresets.Light else CouiPresets.Dark
    val card = colors.card.compositeOver(colors.background)
    val errorColor = CouiDialogDefaults.colors(dark).destructive
    return copy(
        secondaryContainer = colors.container,
        onSecondaryContainer = colors.onSurface,
        background = colors.background,
        onBackground = colors.onSurface,
        surface = colors.surface,
        onSurface = colors.onSurface,
        surfaceVariant = colors.container,
        onSurfaceVariant = colors.onSurfaceVariant,
        surfaceTint = Color.Transparent,
        inverseSurface = inverse.surface,
        inverseOnSurface = inverse.onSurface,
        error = errorColor,
        onError = Color.White,
        errorContainer = errorColor.copy(alpha = 0.12f).compositeOver(card),
        onErrorContainer = errorColor,
        outline = colors.onSurfaceVariant,
        outlineVariant = colors.outlineVariant,
        surfaceDim = colors.background,
        surfaceBright = card,
        surfaceContainerLowest = colors.background,
        surfaceContainerLow = card,
        surfaceContainer = card,
        surfaceContainerHigh = colors.surface,
        surfaceContainerHighest = colors.container,
    )
}
