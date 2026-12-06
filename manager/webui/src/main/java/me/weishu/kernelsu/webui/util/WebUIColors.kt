package me.weishu.kernelsu.webui.util

/** Turns a color map into the `:root { --name: value; }` block the WebUI pages consume. */
object WebUIColors {
    fun toCssVars(colors: Map<String, String>): String = buildString {
        append(":root {\n")
        for ((key, value) in colors) {
            if (hasUnsafeCssChars(key) || hasUnsafeCssChars(value)) continue
            append("  --").append(key).append(": ").append(value).append(";\n")
        }
        append("}\n")
    }

    private fun hasUnsafeCssChars(input: String): Boolean {
        for (c in input) {
            if (c == ';' || c == '}' || c == '\r' || c == '\n') return true
        }
        return false
    }
}
