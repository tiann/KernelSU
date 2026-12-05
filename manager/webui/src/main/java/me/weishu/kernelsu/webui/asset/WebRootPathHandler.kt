package me.weishu.kernelsu.webui.asset

import android.util.Log
import android.webkit.WebResourceResponse
import androidx.annotation.WorkerThread
import androidx.webkit.WebViewAssetLoader
import androidx.webkit.WebViewAssetLoader.PathHandler
import me.weishu.kernelsu.webui.config.WebUIInsets
import me.weishu.kernelsu.webui.platform.WebUIFileSystem
import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream
import java.nio.charset.StandardCharsets
import java.util.zip.GZIPInputStream

private const val DEFAULT_MIME_TYPE = "text/plain"
private const val TAG = "WebRootPathHandler"
private val FORBIDDEN_DATA_DIRS = arrayOf("/data/data", "/data/system")

/** A framework-free description of a resource, so path resolution can be unit-tested. */
internal data class WebRootResource(
    val mimeType: String?,
    val encoding: String? = null,
    val statusCode: Int = 200,
    val reasonPhrase: String = "OK",
    val headers: Map<String, String> = emptyMap(),
    val data: InputStream? = null,
)

/**
 * Serves a module's webroot through the [WebViewAssetLoader].
 *
 * It refuses to escape its webroot (traversal and prefix tricks), refuses the protected
 * /data/data and /data/system trees, gunzips .svgz, and answers the synthetic internal/insets.css
 * and internal/colors.css resources.
 */
class WebRootPathHandler(
    private val fileSystem: WebUIFileSystem,
    webRoot: String,
    private val insetsProvider: () -> WebUIInsets = { WebUIInsets.NativeEnv },
    private val colorsCssProvider: () -> String = { "" },
    private val onInsetsRequested: (Boolean) -> Unit = {},
) : PathHandler {
    private val directory: String =
        runCatching { canonicalDirPath(fileSystem, webRoot) }.getOrNull()
            ?: throw IllegalArgumentException(
                "Failed to resolve the canonical path for the given directory: $webRoot"
            )

    init {
        require(isAllowedInternalStorageDir()) {
            "The given directory \"$webRoot\" doesn't exist under an allowed app internal storage directory"
        }
    }

    @WorkerThread
    override fun handle(path: String): WebResourceResponse {
        val resource = resolve(path) ?: return WebResourceResponse(null, null, null)
        return WebResourceResponse(
            resource.mimeType,
            resource.encoding,
            resource.statusCode,
            resource.reasonPhrase,
            resource.headers,
            resource.data,
        )
    }

    internal fun resolve(path: String): WebRootResource? {
        if (path == "internal/insets.css") {
            onInsetsRequested(true)
            return cssResponse(insetsProvider().css)
        }
        if (path == "internal/colors.css") {
            return cssResponse(colorsCssProvider())
        }
        return try {
            val file = getCanonicalFileIfChild(directory, path)
            if (file == null) {
                Log.e(TAG, "The requested file: $path is outside the mounted directory: $directory")
                return null
            }
            WebRootResource(mimeType = guessMimeType(path), data = openFile(file))
        } catch (e: IOException) {
            Log.e(TAG, "Error opening the requested path: $path", e)
            null
        }
    }

    private fun openFile(path: String): InputStream {
        val stream = fileSystem.openAssetInputStream(path)
        return if (path.endsWith(".svgz")) GZIPInputStream(stream) else stream
    }

    private fun cssResponse(css: String) = WebRootResource(
        mimeType = "text/css",
        encoding = "utf-8",
        data = ByteArrayInputStream(css.toByteArray(StandardCharsets.UTF_8)),
    )

    private fun isAllowedInternalStorageDir(): Boolean {
        for (forbiddenPath in FORBIDDEN_DATA_DIRS) {
            if (directory.startsWith(forbiddenPath)) return false
        }
        return true
    }

    private fun getCanonicalFileIfChild(parent: String, child: String): String? {
        val parentCanonical = canonicalDirPath(fileSystem, parent) ?: return null
        val combined = if (child.startsWith("/")) child else parentCanonical + child
        val childCanonical = fileSystem.canonicalize(combined) ?: return null
        return if (childCanonical.startsWith(parentCanonical)) childCanonical else null
    }

    private fun guessMimeType(filePath: String): String =
        MimeUtil.getMimeFromFileName(filePath) ?: DEFAULT_MIME_TYPE

    companion object {
        internal fun canonicalDirPath(fileSystem: WebUIFileSystem, path: String): String? {
            val canonical = fileSystem.canonicalize(path) ?: return null
            return if (canonical.endsWith("/")) canonical else "$canonical/"
        }
    }
}

