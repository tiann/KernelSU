package me.weishu.kernelsu.ui.webui

import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.surfaceColorAtElevation
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.webui.util.WebUIColors
import top.yukonga.miuix.kmp.theme.MiuixTheme

/**
 * @author rifsxd
 * @date 2025/6/2.
 */
object MonetColorsProvider {

    private val _colorsCssFlow = MutableStateFlow("")

    /**
     * The current theme as a `:root { ... }` CSS block, so the WebUI can restyle live when the
     * theme changes without reloading the page.
     */
    val colorsCssFlow: StateFlow<String> = _colorsCssFlow.asStateFlow()

    private fun setColorsCss(css: String) {
        _colorsCssFlow.value = css
    }

    @Composable
    fun UpdateCss(materialColorScheme: ColorScheme? = null) {
        val colors = when (LocalUiMode.current) {
            UiMode.Miuix -> {
                val colorScheme = MiuixTheme.colorScheme
                buildMonetColors(
                    primary = colorScheme.primary,
                    onPrimary = colorScheme.onPrimary,
                    primaryContainer = colorScheme.primaryContainer,
                    onPrimaryContainer = colorScheme.onPrimaryContainer,
                    inversePrimary = colorScheme.primaryVariant,
                    secondary = colorScheme.secondary,
                    onSecondary = colorScheme.onSecondary,
                    secondaryContainer = colorScheme.secondaryContainer,
                    onSecondaryContainer = colorScheme.onSecondaryContainer,
                    tertiary = colorScheme.tertiaryContainerVariant,
                    onTertiary = colorScheme.tertiaryContainer,
                    tertiaryContainer = colorScheme.tertiaryContainer,
                    onTertiaryContainer = colorScheme.onTertiaryContainer,
                    background = colorScheme.background,
                    onBackground = colorScheme.onBackground,
                    surface = colorScheme.surface,
                    tonalSurface = colorScheme.surfaceContainer,
                    onSurface = colorScheme.onSurface,
                    surfaceVariant = colorScheme.surfaceVariant,
                    onSurfaceVariant = colorScheme.onSurfaceVariantSummary,
                    surfaceTint = colorScheme.primary,
                    inverseSurface = colorScheme.disabledOnSurface,
                    inverseOnSurface = colorScheme.surfaceContainer,
                    error = colorScheme.error,
                    onError = colorScheme.onError,
                    errorContainer = colorScheme.errorContainer,
                    onErrorContainer = colorScheme.onErrorContainer,
                    outline = colorScheme.outline,
                    outlineVariant = colorScheme.dividerLine,
                    scrim = colorScheme.windowDimming,
                    surfaceBright = colorScheme.surface,
                    surfaceDim = colorScheme.surface,
                    surfaceContainer = colorScheme.surfaceContainer,
                    surfaceContainerHigh = colorScheme.surfaceContainerHigh,
                    surfaceContainerHighest = colorScheme.surfaceContainerHighest,
                    surfaceContainerLow = colorScheme.surfaceContainer,
                    surfaceContainerLowest = colorScheme.surfaceContainer,
                )
            }

            UiMode.Material -> {
                val colorScheme = materialColorScheme ?: MaterialTheme.colorScheme
                buildMonetColors(
                    primary = colorScheme.primary,
                    onPrimary = colorScheme.onPrimary,
                    primaryContainer = colorScheme.primaryContainer,
                    onPrimaryContainer = colorScheme.onPrimaryContainer,
                    inversePrimary = colorScheme.inversePrimary,
                    secondary = colorScheme.secondary,
                    onSecondary = colorScheme.onSecondary,
                    secondaryContainer = colorScheme.secondaryContainer,
                    onSecondaryContainer = colorScheme.onSecondaryContainer,
                    tertiary = colorScheme.tertiary,
                    onTertiary = colorScheme.onTertiary,
                    tertiaryContainer = colorScheme.tertiaryContainer,
                    onTertiaryContainer = colorScheme.onTertiaryContainer,
                    background = colorScheme.background,
                    onBackground = colorScheme.onBackground,
                    surface = colorScheme.surface,
                    tonalSurface = colorScheme.surfaceColorAtElevation(1.dp),
                    onSurface = colorScheme.onSurface,
                    surfaceVariant = colorScheme.surfaceVariant,
                    onSurfaceVariant = colorScheme.onSurfaceVariant,
                    surfaceTint = colorScheme.surfaceTint,
                    inverseSurface = colorScheme.inverseSurface,
                    inverseOnSurface = colorScheme.inverseOnSurface,
                    error = colorScheme.error,
                    onError = colorScheme.onError,
                    errorContainer = colorScheme.errorContainer,
                    onErrorContainer = colorScheme.onErrorContainer,
                    outline = colorScheme.outline,
                    outlineVariant = colorScheme.outlineVariant,
                    scrim = colorScheme.scrim,
                    surfaceBright = colorScheme.surfaceBright,
                    surfaceDim = colorScheme.surfaceDim,
                    surfaceContainer = colorScheme.surfaceContainer,
                    surfaceContainerHigh = colorScheme.surfaceContainerHigh,
                    surfaceContainerHighest = colorScheme.surfaceContainerHighest,
                    surfaceContainerLow = colorScheme.surfaceContainerLow,
                    surfaceContainerLowest = colorScheme.surfaceContainerLowest,
                )
            }
        }
        val css = WebUIColors.toCssVars(colors)
        SideEffect {
            setColorsCss(css)
        }
    }

    private fun buildMonetColors(
        primary: Color,
        onPrimary: Color,
        primaryContainer: Color,
        onPrimaryContainer: Color,
        inversePrimary: Color,
        secondary: Color,
        onSecondary: Color,
        secondaryContainer: Color,
        onSecondaryContainer: Color,
        tertiary: Color,
        onTertiary: Color,
        tertiaryContainer: Color,
        onTertiaryContainer: Color,
        background: Color,
        onBackground: Color,
        surface: Color,
        tonalSurface: Color,
        onSurface: Color,
        surfaceVariant: Color,
        onSurfaceVariant: Color,
        surfaceTint: Color,
        inverseSurface: Color,
        inverseOnSurface: Color,
        error: Color,
        onError: Color,
        errorContainer: Color,
        onErrorContainer: Color,
        outline: Color,
        outlineVariant: Color,
        scrim: Color,
        surfaceBright: Color,
        surfaceDim: Color,
        surfaceContainer: Color,
        surfaceContainerHigh: Color,
        surfaceContainerHighest: Color,
        surfaceContainerLow: Color,
        surfaceContainerLowest: Color,
    ): Map<String, String> = mapOf(
        "primary" to primary.toCssValue(),
        "onPrimary" to onPrimary.toCssValue(),
        "primaryContainer" to primaryContainer.toCssValue(),
        "onPrimaryContainer" to onPrimaryContainer.toCssValue(),
        "inversePrimary" to inversePrimary.toCssValue(),
        "secondary" to secondary.toCssValue(),
        "onSecondary" to onSecondary.toCssValue(),
        "secondaryContainer" to secondaryContainer.toCssValue(),
        "onSecondaryContainer" to onSecondaryContainer.toCssValue(),
        "tertiary" to tertiary.toCssValue(),
        "onTertiary" to onTertiary.toCssValue(),
        "tertiaryContainer" to tertiaryContainer.toCssValue(),
        "onTertiaryContainer" to onTertiaryContainer.toCssValue(),
        "background" to background.toCssValue(),
        "onBackground" to onBackground.toCssValue(),
        "surface" to surface.toCssValue(),
        "tonalSurface" to tonalSurface.toCssValue(),
        "onSurface" to onSurface.toCssValue(),
        "surfaceVariant" to surfaceVariant.toCssValue(),
        "onSurfaceVariant" to onSurfaceVariant.toCssValue(),
        "surfaceTint" to surfaceTint.toCssValue(),
        "inverseSurface" to inverseSurface.toCssValue(),
        "inverseOnSurface" to inverseOnSurface.toCssValue(),
        "error" to error.toCssValue(),
        "onError" to onError.toCssValue(),
        "errorContainer" to errorContainer.toCssValue(),
        "onErrorContainer" to onErrorContainer.toCssValue(),
        "outline" to outline.toCssValue(),
        "outlineVariant" to outlineVariant.toCssValue(),
        "scrim" to scrim.toCssValue(),
        "surfaceBright" to surfaceBright.toCssValue(),
        "surfaceDim" to surfaceDim.toCssValue(),
        "surfaceContainer" to surfaceContainer.toCssValue(),
        "surfaceContainerHigh" to surfaceContainerHigh.toCssValue(),
        "surfaceContainerHighest" to surfaceContainerHighest.toCssValue(),
        "surfaceContainerLow" to surfaceContainerLow.toCssValue(),
        "surfaceContainerLowest" to surfaceContainerLowest.toCssValue(),
        "filledTonalButtonContentColor" to onPrimaryContainer.toCssValue(),
        "filledTonalButtonContainerColor" to secondaryContainer.toCssValue(),
        "filledTonalButtonDisabledContentColor" to onSurfaceVariant.toCssValue(),
        "filledTonalButtonDisabledContainerColor" to surfaceVariant.toCssValue(),
        "filledCardContentColor" to onPrimaryContainer.toCssValue(),
        "filledCardContainerColor" to primaryContainer.toCssValue(),
        "filledCardDisabledContentColor" to onSurfaceVariant.toCssValue(),
        "filledCardDisabledContainerColor" to surfaceVariant.toCssValue(),
    )

    private fun Color.toCssValue(): String {
        fun Float.toHex(): String {
            return (this * 255).toInt().coerceIn(0, 255).toString(16).padStart(2, '0')
        }
        return if (alpha == 1f) {
            "#${red.toHex()}${green.toHex()}${blue.toHex()}"
        } else {
            "#${red.toHex()}${green.toHex()}${blue.toHex()}${alpha.toHex()}"
        }
    }
}