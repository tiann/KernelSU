package me.weishu.kernelsu.webui.config

import org.json.JSONObject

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
        get() = buildStyleInjectorJs("__ksu_insets__", css)

    /** Let the WebView resolve the safe-area insets natively through `env()`. */
    data object NativeEnv : WebUIInsets {
        override val css: String
            get() = buildInsetsCss(
                top = "env(safe-area-inset-top, 0px)",
                right = "env(safe-area-inset-right, 0px)",
                bottom = "env(safe-area-inset-bottom, 0px)",
                left = "env(safe-area-inset-left, 0px)",
            )
    }

    /** Explicit pixel insets the host computed, for WebViews without native `env()` support. */
    data class Custom(
        val top: Int,
        val bottom: Int,
        val left: Int,
        val right: Int,
    ) : WebUIInsets {
        override val css: String
            get() = buildInsetsCss(
                top = "${top}px",
                right = "${right}px",
                bottom = "${bottom}px",
                left = "${left}px",
            )

        companion object {
            val ZERO = Custom(0, 0, 0, 0)
        }
    }
}

private fun buildInsetsCss(
    top: String,
    right: String,
    bottom: String,
    left: String,
): String = buildString {
    append(":root {\n")
    append("  --safe-area-inset-top: ").append(top).append(";\n")
    append("  --safe-area-inset-right: ").append(right).append(";\n")
    append("  --safe-area-inset-bottom: ").append(bottom).append(";\n")
    append("  --safe-area-inset-left: ").append(left).append(";\n")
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

internal fun buildStyleInjectorJs(id: String, css: String): String = buildString {
    val quotedId = JSONObject.quote(id)
    if (css.isEmpty()) {
        append("(function() {\n")
        append("  var style = document.getElementById(").append(quotedId).append(");\n")
        append("  if (style) style.remove();\n")
        append("})();\n")
        return@buildString
    }
    append("(function() {\n")
    append("  var parent = document.head || document.documentElement;\n")
    append("  if (!parent) return;\n")
    append("  var style = document.getElementById(").append(quotedId).append(");\n")
    append("  if (!style) {\n")
    append("    style = document.createElement('style');\n")
    append("    style.id = ").append(quotedId).append(";\n")
    append("    parent.appendChild(style);\n")
    append("  }\n")
    append("  style.textContent = ").append(JSONObject.quote(css)).append(";\n")
    append("})();\n")
}
