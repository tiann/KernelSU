package me.weishu.kernelsu.webui.platform

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import me.weishu.kernelsu.webui.util.writeWebUIDownload
import java.io.InputStream

/** A single download request handed to a [WebUIDownloadSink]. */
data class DownloadSaveRequest(
    val fileName: String,
    val mimeType: String,
    val source: InputStream,
    val contentLength: Long = -1L,
)

/**
 * Where a WebUI download ends up. The default writes to the public Downloads collection, but a host
 * can plug in its own sink (private storage, SAF, ...) without touching the bridge.
 */
interface WebUIDownloadSink {
    fun save(request: DownloadSaveRequest, onProgress: (Int) -> Unit): Result<Uri>

    fun onDownloadStarted(fileName: String, mimeType: String): Any? = null

    fun onDownloadProgress(token: Any?, progress: Int) {}

    fun onDownloadCompleted(token: Any?, uri: Uri, fileName: String, mimeType: String) {}

    fun onDownloadFailed(token: Any?, fileName: String, error: Throwable) {}
}

/** Writes downloads into `MediaStore.Downloads`, keeping the row hidden until it is complete. */
open class MediaStoreDownloadSink(private val context: Context) : WebUIDownloadSink {
    override fun save(request: DownloadSaveRequest, onProgress: (Int) -> Unit): Result<Uri> = runCatching {
        val collection = MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, request.fileName)
            put(MediaStore.MediaColumns.MIME_TYPE, request.mimeType)
            put(MediaStore.MediaColumns.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val uri = context.contentResolver.insert(collection, values)
            ?: error("Failed to create download")
        try {
            val output = context.contentResolver.openOutputStream(uri)
                ?: error("Failed to open download")
            output.use { stream ->
                writeWebUIDownload(request.source, stream) { written ->
                    val total = request.contentLength
                    val progress = if (total <= 0L) {
                        0
                    } else {
                        ((written * 100L) / total).toInt().coerceIn(0, 100)
                    }
                    onProgress(progress)
                }
            }
            val published = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
            if (context.contentResolver.update(uri, published, null, null) != 1) {
                error("Failed to publish download")
            }
            uri
        } catch (throwable: Throwable) {
            try {
                context.contentResolver.delete(uri, null, null)
            } catch (cleanupError: RuntimeException) {
                throwable.addSuppressed(cleanupError)
            }
            throw throwable
        }
    }
}
