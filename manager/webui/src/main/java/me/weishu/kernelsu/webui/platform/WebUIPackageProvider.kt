package me.weishu.kernelsu.webui.platform

import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.ApplicationInfo
import android.graphics.Bitmap
import android.graphics.drawable.BitmapDrawable
import androidx.core.content.pm.PackageInfoCompat
import androidx.core.graphics.scale

/** A package as the WebUI sees it. \`userId\` is derived from the uid for one row per user. */
data class WebUIPackageInfo(
    val packageName: String,
    val versionName: String,
    val versionCode: Long,
    val appLabel: String,
    val isSystem: Boolean?,
    val uid: Int?,
    val userId: Int? = uid?.let { it / 100000 },
)

/** The seam over \`PackageManager\`, so \`ksu.pm()\` can be tested without a device. */
interface WebUIPackageProvider {
    fun listPackages(): List<WebUIPackageInfo>
    fun loadAppIcon(packageName: String, sizePx: Int): Bitmap?
}

class DefaultPackageProvider(private val context: Context) : WebUIPackageProvider {
    // The default implementation honours the host app's package visibility; a host that needs the
    // full package list overrides WebUIPackageProvider instead of relying on this fallback.
    @SuppressLint("QueryAllPackagesPermission", "QueryPermissionsNeeded")
    override fun listPackages(): List<WebUIPackageInfo> {
        val packageManager = context.packageManager
        val packages = runCatching { packageManager.getInstalledPackages(0) }.getOrDefault(emptyList())
        val result = ArrayList<WebUIPackageInfo>(packages.size)
        for (pkg in packages) {
            val app = pkg.applicationInfo ?: continue
            val label = runCatching {
                packageManager.getApplicationLabel(app).toString()
            }.getOrDefault(pkg.packageName)
            val isSystem = (app.flags and ApplicationInfo.FLAG_SYSTEM) != 0
            result.add(
                WebUIPackageInfo(
                    packageName = pkg.packageName,
                    versionName = pkg.versionName ?: "",
                    versionCode = PackageInfoCompat.getLongVersionCode(pkg),
                    appLabel = label,
                    isSystem = isSystem,
                    uid = app.uid,
                )
            )
        }
        return result
    }

    override fun loadAppIcon(packageName: String, sizePx: Int): Bitmap? {
        val packageManager = context.packageManager
        val drawable = runCatching { packageManager.getApplicationIcon(packageName) }.getOrNull() ?: return null
        val bitmap = (drawable as? BitmapDrawable)?.bitmap ?: return null
        if (bitmap.width >= sizePx && bitmap.height >= sizePx) return bitmap
        return bitmap.scale(sizePx, sizePx)
    }
}
