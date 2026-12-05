package me.weishu.kernelsu.webui.config

import me.weishu.kernelsu.webui.util.Json

/**
 * Window insets the host wants the page to apply as CSS variables.
 *
 * [NativeEnv] defers to the WebView's native `env(safe-area-inset-*)` support, while [Custom]
 * carries explicit pixel values the host computed itself. Both produce the same set of
 * `--safe-area-inset-*`, `--window-inset-*` and `--f7-safe-area-*` variables so a page can style
 * itself against either source without knowing which one the host chose.
 */
sealed interface WebUIInsets {
    /** CSS text that defines the inset variables as `:root` custom properties. */
    val css: String

    /** JavaScript that installs or refreshes the `<style id="__ksu_insets__">` block with [css]. */
    val js: String
        get() = buildString {
            append("(function() {\n")
            append("  var parent = document.head || document.documentElement;\n")
            append("  if (!parent) return;\n")
            append("  var style = document.getElementById('__ksu_insets__');\n")
            append("  if (!style) {\n")
            append("    style = document.createElement('style');\n")
            append("    style.id = '__ksu_insets__';\n")
            append("    parent.appendChild(style);\n")
            append("  }\n")
            append("  style.textContent = ").append(Json.quote(css)).append(";\n")
            append("})();\n")
        }

    /** Let the WebView resolve the safe-area insets natively through `env()`. */
    data object NativeEnv : WebUIInsets {
        override val css: String
            get() = buildString {
                append(":root {\n")
                append("  --safe-area-inset-top: env(safe-area-inset-top, 0px);\n")
                append("  --safe-area-inset-right: env(safe-area-inset-right, 0px);\n")
                append("  --safe-area-inset-bottom: env(safe-area-inset-bottom, 0px);\n")
                append("  --safe-area-inset-left: env(safe-area-inset-left, 0px);\n")
                append("  --window-inset-top: var(--safe-area-inset-top);\n")
                append("  --window-inset-bottom: var(--safe-area-inset-bottom);\n")
                append("  --window-inset-left: var(--safe-area-inset-left);\n")
                append("  --window-inset-right: var(--safe-area-inset-right);\n")
                append("  --f7-safe-area-top: var(--window-inset-top) !important;\n")
                append("  --f7-safe-area-bottom: var(--window-inset-bottom) !important;\n")
                append("  --f7-safe-area-left: var(--window-inset-left) !important;\n")
                append("  --f7-safe-area-right: var(--window-inset-right) !important;\n")
                append("}\n")
            }
    }

    /** Explicit pixel insets the host computed, for WebViews without native `env()` support. */
    data class Custom(
        val top: Int,
        val bottom: Int,
        val left: Int,
        val right: Int,
    ) : WebUIInsets {
        override val css: String
            get() = buildString {
                append(":root {\n")
                append("  --safe-area-inset-top: ${top}px;\n")
                append("  --safe-area-inset-bottom: ${bottom}px;\n")
                append("  --safe-area-inset-left: ${left}px;\n")
                append("  --safe-area-inset-right: ${right}px;\n")
                append("  --window-inset-top: var(--safe-area-inset-top);\n")
                append("  --window-inset-bottom: var(--safe-area-inset-bottom);\n")
                append("  --window-inset-left: var(--safe-area-inset-left);\n")
                append("  --window-inset-right: var(--safe-area-inset-right);\n")
                append("  --f7-safe-area-top: var(--window-inset-top) !important;\n")
                append("  --f7-safe-area-bottom: var(--window-inset-bottom) !important;\n")
                append("  --f7-safe-area-left: var(--window-inset-left) !important;\n")
                append("  --f7-safe-area-right: var(--window-inset-right) !important;\n")
                append("}\n")
            }

        companion object {
            val ZERO = Custom(0, 0, 0, 0)
        }
    }
}
