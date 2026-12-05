package me.weishu.kernelsu.webui.util

/** Turns a color map into the `:root { --name: value; }` block the WebUI pages consume. */
object WebUIColors {
    fun toCssVars(colors: Map<String, String>): String = buildString {
        append(":root {\n")
        for ((key, value) in colors) {
            append("  --").append(key).append(": ").append(value).append(";\n")
        }
        append("}\n")
    }
}
