package me.weishu.kernelsu.webui.platform

import android.util.Log
import me.weishu.kernelsu.webui.config.WebUIModuleTarget
import org.json.JSONObject
import java.io.IOException

private const val TAG = "WebUIModuleInfoProvider"

/** Produces the JSON returned by ksu.moduleInfo() for the current module. */
fun interface WebUIModuleInfoProvider {
    fun getModuleInfoJson(target: WebUIModuleTarget, fs: WebUIFileSystem): String
}

/** Reads module.prop and enriches it with the module id and directory. */
class ModulePropInfoProvider : WebUIModuleInfoProvider {
    override fun getModuleInfoJson(target: WebUIModuleTarget, fs: WebUIFileSystem): String {
        val properties = LinkedHashMap<String, String>()
        try {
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
        } catch (error: IOException) {
            Log.w(TAG, "Could not read module.prop for ${target.id}", error)
        }

        val json = JSONObject()
        for ((key, value) in properties) {
            if (key == "id" || key == "moduleDir") continue
            json.put(key, value)
        }
        json.put("id", target.id)
        json.put("moduleDir", target.modDir)
        return json.toString()
    }
}
