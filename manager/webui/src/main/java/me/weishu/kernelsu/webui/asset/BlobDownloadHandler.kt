package me.weishu.kernelsu.webui.asset

import android.util.Log
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import java.io.ByteArrayInputStream
import java.io.File
import java.io.FileInputStream
import java.io.FilterInputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.util.Base64
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

/**
 * Serves blob downloads by spooling chunks to a temporary file before the WebView requests the
 * generated internal URL.
 *
 * One instance per WebUI window: the blob URL carries the id and each window registers only its
 * own ids, so closing one window never destroys another's in-flight download.
 */
internal class BlobDownloadHandler {
    companion object {
        const val BLOB_DOWNLOAD_HOST = "blob-download.kernelsu.internal"
        private const val STALE_THRESHOLD_MS = 5 * 60 * 1000L
        private const val MAX_PENDING_DOWNLOADS = 16
        private const val MAX_DOWNLOAD_BYTES = 512L * 1024 * 1024
        private const val DEFAULT_MIME_TYPE = "application/octet-stream"
    }

    private val registerLock = Any()
    private val pendingDownloads = ConcurrentHashMap<String, PendingDownload>()

    @Volatile
    private var lastCleanupTime = System.currentTimeMillis()

    internal data class PendingDownload(
        val fileName: String,
        val mimeType: String,
        val tempFile: File,
        val outputStream: OutputStream,
        val createdAt: Long = System.currentTimeMillis(),
        var totalBytes: Long = 0L,
        @Volatile var completed: Boolean = false,
        @Volatile var closed: Boolean = false,
    )

    /** Registers a new blob download session and returns its internal URL. */
    fun registerBlobDownload(fileName: String, mimeType: String?, cacheDir: File): String {
        val now = System.currentTimeMillis()
        if (now - lastCleanupTime > STALE_THRESHOLD_MS || pendingDownloads.size >= MAX_PENDING_DOWNLOADS) {
            lastCleanupTime = now
            cleanupStaleDownloads()
        }
        check(pendingDownloads.size < MAX_PENDING_DOWNLOADS) { "Too many pending blob downloads" }

        val downloadId = UUID.randomUUID().toString()
        val tempFile = File.createTempFile("ksu-blob-", ".download", cacheDir)
        val outputStream = try {
            tempFile.outputStream().buffered(64 * 1024)
        } catch (throwable: Throwable) {
            deleteTempFile(tempFile)
            throw throwable
        }
        val normalizedMimeType = mimeType?.trim()?.takeIf { it.isNotEmpty() } ?: DEFAULT_MIME_TYPE
        val entry = PendingDownload(
            fileName = fileName,
            mimeType = normalizedMimeType,
            tempFile = tempFile,
            outputStream = outputStream,
        )
        val registered = synchronized(registerLock) {
            if (pendingDownloads.size >= MAX_PENDING_DOWNLOADS) {
                false
            } else {
                pendingDownloads[downloadId] = entry
                true
            }
        }
        if (!registered) {
            closeTempOutput(outputStream)
            deleteTempFile(tempFile)
            throw IllegalStateException("Too many pending blob downloads")
        }
        return "https://$BLOB_DOWNLOAD_HOST/$downloadId"
    }

    /** Writes one base64 encoded chunk to the session. */
    fun writeChunk(downloadId: String, base64Chunk: String): Boolean {
        val download = pendingDownloads[downloadId] ?: return false
        return try {
            val bytes = Base64.getMimeDecoder().decode(base64Chunk)
            synchronized(download) {
                if (download.closed || download.completed) return false
                check(download.totalBytes + bytes.size <= MAX_DOWNLOAD_BYTES) {
                    "Blob download exceeds maximum size limit"
                }
                download.outputStream.write(bytes)
                download.totalBytes += bytes.size
            }
            true
        } catch (e: Exception) {
            Log.e("BlobDownloadHandler", "Failed to write chunk for $downloadId", e)
            closeDownload(downloadId)
            false
        }
    }

    /** Marks the download complete and makes the spooled file available to WebView. */
    fun completeDownload(downloadId: String): Boolean {
        val download = pendingDownloads[downloadId] ?: return false
        return try {
            synchronized(download) {
                if (download.closed || download.completed) return false
                download.outputStream.flush()
                download.outputStream.close()
                download.completed = true
            }
            true
        } catch (e: Exception) {
            Log.e("BlobDownloadHandler", "Failed to complete download $downloadId", e)
            closeDownload(downloadId)
            false
        }
    }

    fun cancelDownload(downloadId: String) = closeDownload(downloadId)

    /** Intercepts requests to the internal blob URL and serves the completed file. */
    fun shouldInterceptRequest(request: WebResourceRequest): WebResourceResponse? {
        val url = request.url
        if (!matchesBlobHost(url.scheme, url.host)) return null

        val downloadId = url.path?.removePrefix("/")?.takeIf { it.isNotEmpty() }
            ?: return createErrorResponse("Invalid download ID")
        val download = pendingDownloads[downloadId]
            ?: return createErrorResponse("Download not found")
        synchronized(download) {
            if (download.closed) return createErrorResponse("Download not found")
            if (!download.completed) return createErrorResponse("Download is not ready")
        }

        val input = runCatching { FileInputStream(download.tempFile) }.getOrElse {
            closeDownload(downloadId)
            return createErrorResponse("Download not found")
        }
        return WebResourceResponse(
            download.mimeType.ifBlank { DEFAULT_MIME_TYPE },
            null,
            CleanupInputStream(input) { closeDownload(downloadId) },
        ).apply {
            responseHeaders = mapOf(
                "Content-Disposition" to "attachment; filename=\"${download.fileName}\"",
                "Access-Control-Allow-Origin" to "*",
            )
        }
    }

    internal fun matchesBlobHost(scheme: String?, host: String?): Boolean =
        scheme.equals("https", ignoreCase = true) && host.equals(BLOB_DOWNLOAD_HOST, ignoreCase = true)

    private fun closeDownload(downloadId: String) {
        val download = pendingDownloads.remove(downloadId) ?: return
        synchronized(download) {
            if (download.closed) return
            download.closed = true
            try {
                closeTempOutput(download.outputStream)
            } finally {
                deleteTempFile(download.tempFile)
            }
        }
    }

    private fun closeTempOutput(outputStream: OutputStream) {
        try {
            outputStream.close()
        } catch (error: IOException) {
            Log.w("BlobDownloadHandler", "Could not close temporary download", error)
        }
    }

    private fun deleteTempFile(tempFile: File) {
        try {
            if (!tempFile.delete()) Log.w("BlobDownloadHandler", "Could not delete temporary download")
        } catch (error: SecurityException) {
            Log.w("BlobDownloadHandler", "Could not delete temporary download", error)
        }
    }

    private fun createErrorResponse(message: String) = WebResourceResponse(
        "text/plain",
        "utf-8",
        404,
        "Not Found",
        emptyMap(),
        ByteArrayInputStream(message.toByteArray(Charsets.UTF_8)),
    )

    private fun cleanupStaleDownloads() {
        val now = System.currentTimeMillis()
        val staleIds = pendingDownloads.entries
            .filter { now - it.value.createdAt > STALE_THRESHOLD_MS }
            .map { it.key }
        staleIds.forEach { downloadId ->
            Log.w("BlobDownloadHandler", "Cleaning up stale download: $downloadId")
            closeDownload(downloadId)
        }
    }

    fun cleanup() = pendingDownloads.keys.toList().forEach(::closeDownload)

    private class CleanupInputStream(
        input: InputStream,
        private val onClose: () -> Unit,
    ) : FilterInputStream(input) {
        override fun close() {
            try {
                super.close()
            } catch (error: IOException) {
                Log.w("BlobDownloadHandler", "Could not close download response", error)
            } finally {
                onClose()
            }
        }
    }
}
