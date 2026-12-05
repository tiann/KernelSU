package me.weishu.kernelsu.webui.util

import android.content.Context
import androidx.webkit.WebViewCompat

/** The WebView implementation currently installed on the device. */
data class WebViewVersionInfo(
    val majorVersion: Int,
    val packageName: String,
    val versionName: String?,
)

object WebViewVersionUtil {
    /** WebView versions at or above this expose `env(safe-area-inset-*)` natively. */
    const val MIN_INSETS_VERSION = 144
    private const val DEFAULT_WEBVIEW_PACKAGE = "com.google.android.webview"

    fun detect(context: Context): WebViewVersionInfo {
        val pkg = runCatching { WebViewCompat.getCurrentWebViewPackage(context) }.getOrNull()
        val versionName = pkg?.versionName
        return WebViewVersionInfo(
            majorVersion = parseMajorVersion(versionName),
            packageName = pkg?.packageName ?: DEFAULT_WEBVIEW_PACKAGE,
            versionName = versionName,
        )
    }

    fun parseMajorVersion(versionName: String?): Int =
        versionName?.substringBefore('.')?.toIntOrNull() ?: 0
}
