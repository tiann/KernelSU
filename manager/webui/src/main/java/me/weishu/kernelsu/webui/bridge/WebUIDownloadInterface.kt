package me.weishu.kernelsu.webui.bridge

import android.util.Log
import android.webkit.JavascriptInterface
import androidx.core.net.toUri
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import me.weishu.kernelsu.webui.asset.BlobDownloadHandler
import me.weishu.kernelsu.webui.platform.DownloadSaveRequest
import me.weishu.kernelsu.webui.platform.WebUIDownloadSink
import me.weishu.kernelsu.webui.session.WebUIEffect
import me.weishu.kernelsu.webui.util.resolveWebUIDownloadMimeType
import me.weishu.kernelsu.webui.util.sanitizeWebUIDownloadFileName
import java.io.ByteArrayInputStream
import java.io.Closeable
import java.io.File
import java.util.Base64

/**
 * The ksu_download JavaScript bridge. Large downloads are spooled through [BlobDownloadHandler];
 * small ones go straight to the [WebUIDownloadSink]. External links become an [WebUIEffect].
 */
internal class WebUIDownloadInterface(
    private val downloadSink: WebUIDownloadSink,
    private val blobs: BlobDownloadHandler,
    private val cacheDirProvider: () -> File,
    private val emitEffect: (WebUIEffect) -> Unit,
) : Closeable {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    @JavascriptInterface
    fun openExternal(url: String) {
        val scheme = runCatching { url.toUri().scheme }.getOrNull()
        if (scheme != "http" && scheme != "https") return
        emitEffect(WebUIEffect.OpenExternalUrl(url))
    }

    @JavascriptInterface
    fun save(base64: String, fileName: String?) {
        val displayName = sanitizeWebUIDownloadFileName(fileName)
        val mimeType = resolveWebUIDownloadMimeType(displayName, null)
        scope.launch {
            val token = downloadSink.onDownloadStarted(displayName, mimeType)
            try {
                val decoded = Base64.getMimeDecoder().decode(base64)
                val request = DownloadSaveRequest(
                    fileName = displayName,
                    mimeType = mimeType,
                    source = ByteArrayInputStream(decoded),
                    contentLength = decoded.size.toLong(),
                )
                downloadSink.save(request) { progress ->
                    downloadSink.onDownloadProgress(token, progress)
                }.onSuccess { uri ->
                    downloadSink.onDownloadCompleted(token, uri, displayName, mimeType)
                }.onFailure { throwable ->
                    downloadSink.onDownloadFailed(token, displayName, throwable)
                    Log.e("WebUIDownload", "Failed to save $displayName", throwable)
                }
            } catch (throwable: Throwable) {
                downloadSink.onDownloadFailed(token, displayName, throwable)
                Log.e("WebUIDownload", "Failed to save $displayName", throwable)
            }
        }
    }

    @JavascriptInterface
    fun startChunkedDownload(fileName: String?, mimeType: String?): String {
        return runCatching {
            blobs.registerBlobDownload(
                sanitizeWebUIDownloadFileName(fileName),
                mimeType,
                cacheDirProvider(),
            )
        }.getOrElse {
            Log.e("WebUIDownload", "Failed to start chunked download", it)
            ""
        }
    }

    @JavascriptInterface
    fun writeDownloadChunk(downloadId: String, base64Chunk: String): Boolean =
        blobs.writeChunk(downloadId, base64Chunk)

    @JavascriptInterface
    fun completeChunkedDownload(downloadId: String): Boolean = blobs.completeDownload(downloadId)

    @JavascriptInterface
    fun cancelChunkedDownload(downloadId: String) {
        blobs.cancelDownload(downloadId)
    }

    override fun close() {
        scope.cancel()
        blobs.cleanup()
    }
}
