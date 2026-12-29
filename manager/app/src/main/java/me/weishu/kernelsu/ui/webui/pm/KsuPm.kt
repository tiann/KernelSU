package me.weishu.kernelsu.ui.webui.pm

import android.content.pm.ApplicationInfo
import android.webkit.JavascriptInterface
import androidx.core.content.pm.PackageInfoCompat
import me.weishu.kernelsu.data.model.InstalledPackage
import me.weishu.kernelsu.ui.webui.webUIPackages
import org.json.JSONArray
import org.json.JSONObject

object KsuPm {
    private const val KSU_PM_VERSION = 1

    @JavascriptInterface
    fun version(): Int = KSU_PM_VERSION

    internal fun packageNames(type: String): List<String> {
        val filter = type.lowercase()
        return webUIPackages()
            .filter {
                val flags = it.applicationInfo.flags
                when (filter) {
                    "system" -> (flags and ApplicationInfo.FLAG_SYSTEM) != 0
                    "user" -> (flags and ApplicationInfo.FLAG_SYSTEM) == 0
                    else -> true
                }
            }
            .map { it.packageName }
    }

    @JavascriptInterface
    fun listPackages(type: String): String = JSONArray(packageNames(type).distinct().sorted()).toString()

    @JavascriptInterface
    fun getPackagesInfo(packageNamesJson: String): String {
        val packageNames = JSONArray(packageNamesJson)
        val appsByPackage = webUIPackages().groupBy { it.packageName }
        val jsonArray = JSONArray()
        for (i in 0 until packageNames.length()) {
            val pkgName = packageNames.getString(i)
            val matches = appsByPackage[pkgName]
            if (matches.isNullOrEmpty()) {
                val error = JSONObject()
                error.put("packageName", pkgName)
                error.put("error", "Package not found or inaccessible")
                jsonArray.put(error)
                continue
            }
            for (pkg in matches.sortedBy { it.uid }) {
                jsonArray.put(buildInfo(pkg).put("userId", pkg.uid / 100000))
            }
        }
        return jsonArray.toString()
    }

    internal fun buildInfo(app: InstalledPackage): JSONObject {
        val pkg = app.packageInfo
        return JSONObject().apply {
            put("packageName", pkg.packageName)
            put("versionName", pkg.versionName ?: "")
            put("versionCode", PackageInfoCompat.getLongVersionCode(pkg))
            put("appLabel", app.label)
            put("isSystem", (app.applicationInfo.flags and ApplicationInfo.FLAG_SYSTEM) != 0)
            put("uid", app.uid)
        }
    }
}
