package me.weishu.kernelsu.webui.platform

import me.weishu.kernelsu.webui.config.WebUIModuleTarget
import me.weishu.kernelsu.webui.util.Json
import me.weishu.kernelsu.webui.util.JsonElement

/** Produces the JSON returned by ksu.moduleInfo() for the current module. */
fun interface WebUIModuleInfoProvider {
    fun getModuleInfoJson(target: WebUIModuleTarget, fs: WebUIFileSystem): String
}

/** Reads module.prop and enriches it with the module id and directory. */
class ModulePropInfoProvider : WebUIModuleInfoProvider {
    override fun getModuleInfoJson(target: WebUIModuleTarget, fs: WebUIFileSystem): String {
        val properties = LinkedHashMap<String, String>()
        runCatching {
            fs.openInputStream("${target.modDir}/module.prop").bufferedReader(Charsets.UTF_8).use { reader ->
                reader.forEachLine { raw ->
                    val line = raw.trim()
                    if (line.isEmpty() || line.startsWith("#")) return@forEachLine
                    val separator = line.indexOf('=')
                    if (separator <= 0) return@forEachLine
                    val key = line.substring(0, separator).trim()
                    val value = line.substring(separator + 1).trim()
                    if (key.isNotEmpty()) properties[key] = value
                }
            }
        }

        val fields = ArrayList<Pair<String, JsonElement>>()
        for ((key, value) in properties) {
            if (key == "id" || key == "moduleDir") continue
            fields.add(key to Json.string(value))
        }
        fields.add("id" to Json.string(target.id))
        fields.add("moduleDir" to Json.string(target.modDir))
        return JsonElement.Obj(fields).toJsonString()
    }
}
