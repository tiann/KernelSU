package me.weishu.kernelsu.webui.bridge.pm

import android.webkit.JavascriptInterface
import me.weishu.kernelsu.webui.platform.WebUIPackageInfo
import me.weishu.kernelsu.webui.platform.WebUIPackageProvider
import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale

/** The ksu.pm() bridge. Rows carry a per-user userId so a multi-user device yields one row per user. */
internal class KsuPm(private val provider: WebUIPackageProvider) {
    @JavascriptInterface
    fun version(): Int = KSU_PM_VERSION

    @JavascriptInterface
    fun listPackages(type: String): String = buildListPackages(provider, type)

    @JavascriptInterface
    fun getPackagesInfo(packageNamesJson: String): String =
        buildPackagesInfo(provider, packageNamesJson, includeUserId = true)

    companion object {
        const val KSU_PM_VERSION = 1

        internal fun buildListPackages(provider: WebUIPackageProvider, type: String): String {
            val names = provider.listPackages()
                .filter { matchesType(it, type) }
                .map { it.packageName }
                .distinct()
                .sorted()
            return JSONArray(names).toString()
        }

        internal fun buildPackagesInfo(
            provider: WebUIPackageProvider,
            packageNamesJson: String,
            includeUserId: Boolean,
        ): String {
            if (packageNamesJson.isBlank()) return "[]"
            val arr = runCatching { JSONArray(packageNamesJson) }.getOrNull() ?: return "[]"
            val names = (0 until arr.length()).mapNotNull { arr.opt(it) as? String }
            val appsByPackage = provider.listPackages().groupBy { it.packageName }
            val items = JSONArray()
            for (name in names) {
                val matches = appsByPackage[name]
                if (matches.isNullOrEmpty()) {
                    items.put(
                        JSONObject()
                            .put("packageName", name)
                            .put("error", "Package not found or inaccessible")
                    )
                    continue
                }
                for (info in matches.sortedBy { it.uid ?: Int.MAX_VALUE }) {
                    items.put(buildInfo(info, includeUserId))
                }
            }
            return items.toString()
        }

        private fun matchesType(info: WebUIPackageInfo, type: String): Boolean = when (type.lowercase(Locale.ROOT)) {
            "system" -> info.isSystem == true
            "user" -> info.isSystem == false
            else -> true
        }

        private fun buildInfo(info: WebUIPackageInfo, includeUserId: Boolean): JSONObject =
            JSONObject().apply {
                put("packageName", info.packageName)
                put("versionName", info.versionName)
                put("versionCode", info.versionCode)
                put("appLabel", info.appLabel)
                put("isSystem", info.isSystem ?: JSONObject.NULL)
                put("uid", info.uid ?: JSONObject.NULL)
                if (includeUserId) {
                    put("userId", info.userId ?: JSONObject.NULL)
                }
            }
    }
}
