package me.weishu.kernelsu.webui.bridge.pm

import android.webkit.JavascriptInterface
import me.weishu.kernelsu.webui.platform.WebUIPackageInfo
import me.weishu.kernelsu.webui.platform.WebUIPackageProvider
import me.weishu.kernelsu.webui.util.Json
import me.weishu.kernelsu.webui.util.JsonElement
import me.weishu.kernelsu.webui.util.arrayItems

/** The ksu.pm() bridge. Rows carry a per-user userId so a multi-user device yields one row per user. */
class KsuPm(private val provider: WebUIPackageProvider) {
    @JavascriptInterface
    fun version(): Int = KSU_PM_VERSION

    @JavascriptInterface
    fun listPackages(type: String): String = buildListPackages(provider, type)

    @JavascriptInterface
    fun getPackagesInfo(packageNamesJson: String): String =
        buildPackagesInfo(provider, packageNamesJson, includeUserId = true)

    companion object {
        const val KSU_PM_VERSION = 1

        fun buildListPackages(provider: WebUIPackageProvider, type: String): String {
            val names = provider.listPackages()
                .filter { matchesType(it, type) }
                .map { it.packageName }
                .distinct()
                .sorted()
            return JsonElement.Arr(names.map { Json.string(it) }).toJsonString()
        }

        fun buildPackagesInfo(
            provider: WebUIPackageProvider,
            packageNamesJson: String,
            includeUserId: Boolean,
        ): String {
            val names = Json.parse(packageNamesJson)?.arrayItems()
                ?.mapNotNull { (it as? JsonElement.Str)?.value }
                ?: emptyList()
            val appsByPackage = provider.listPackages().groupBy { it.packageName }
            val items = ArrayList<JsonElement>()
            for (name in names) {
                val matches = appsByPackage[name]
                if (matches.isNullOrEmpty()) {
                    items.add(
                        JsonElement.Obj(
                            listOf(
                                "packageName" to Json.string(name),
                                "error" to Json.string("Package not found or inaccessible"),
                            )
                        )
                    )
                    continue
                }
                for (info in matches.sortedBy { it.uid ?: Int.MAX_VALUE }) {
                    items.add(buildInfo(info, includeUserId))
                }
            }
            return JsonElement.Arr(items).toJsonString()
        }

        private fun matchesType(info: WebUIPackageInfo, type: String): Boolean = when (type.lowercase()) {
            "system" -> info.isSystem == true
            "user" -> info.isSystem == false
            else -> true
        }

        private fun buildInfo(info: WebUIPackageInfo, includeUserId: Boolean): JsonElement {
            val fields = ArrayList<Pair<String, JsonElement>>()
            fields.add("packageName" to Json.string(info.packageName))
            fields.add("versionName" to Json.string(info.versionName))
            fields.add("versionCode" to Json.number(info.versionCode))
            fields.add("appLabel" to Json.string(info.appLabel))
            fields.add("isSystem" to (info.isSystem?.let { Json.bool(it) } ?: Json.nullValue))
            fields.add("uid" to (info.uid?.let { Json.number(it) } ?: Json.nullValue))
            if (includeUserId) {
                fields.add("userId" to (info.userId?.let { Json.number(it) } ?: Json.nullValue))
            }
            return JsonElement.Obj(fields)
        }
    }
}
