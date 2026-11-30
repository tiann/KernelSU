package me.weishu.kernelsu.ui

import androidx.compose.runtime.staticCompositionLocalOf

enum class UiMode {
    Miuix,
    Material,
}

enum class UiStyle(val value: String, val label: String, val mode: UiMode) {
    Miuix("miuix", "Miuix", UiMode.Miuix),
    Material("material", "Material", UiMode.Material),
    Coui("coui", "COUI", UiMode.Material);

    companion object {
        @JvmStatic
        fun fromValue(value: String?): UiStyle = entries.find { it.value == value } ?: Miuix
    }
}

val LocalUiMode = staticCompositionLocalOf { UiMode.Miuix }
val LocalUiStyle = staticCompositionLocalOf { UiStyle.Miuix }
