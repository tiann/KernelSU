package me.weishu.kernelsu.webui.util

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.webkit.WebChromeClient

/** Bridges the WebView file chooser to a host activity result. */
object WebUIFileChooserHelper {
    fun createChooserIntent(params: WebChromeClient.FileChooserParams?): Intent {
        val intent = params?.createIntent()
            ?: Intent(Intent.ACTION_GET_CONTENT).apply { type = "*/*" }
        if (params?.mode == WebChromeClient.FileChooserParams.MODE_OPEN_MULTIPLE) {
            intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        }
        return intent
    }

    fun extractUris(resultCode: Int, data: Intent?): Array<Uri>? {
        if (resultCode != Activity.RESULT_OK || data == null) return null
        val clip = data.clipData
        if (clip != null) {
            val uris = ArrayList<Uri>(clip.itemCount)
            for (i in 0 until clip.itemCount) {
                clip.getItemAt(i)?.uri?.let { uris.add(it) }
            }
            return if (uris.isEmpty()) null else uris.toTypedArray()
        }
        return data.data?.let { arrayOf(it) }
    }
}
