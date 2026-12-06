package me.weishu.kernelsu.webui.util

import java.io.InputStream
import java.io.OutputStream
import java.net.URLConnection

internal const val DEFAULT_WEBUI_DOWNLOAD_NAME = "download.bin"
private const val MAX_DOWNLOAD_FILENAME_LENGTH = 200
private const val MAX_PRESERVED_EXTENSION_LENGTH = 20
private const val FORBIDDEN_FILENAME_CHARS = "\";:*?<>|"

/** Strips directory components, control/unsafe characters, and caps length to a safe filename. */
fun sanitizeWebUIDownloadFileName(requestedFileName: String?): String {
    val trimmed = requestedFileName?.trim().orEmpty()
    if (trimmed.isEmpty()) return DEFAULT_WEBUI_DOWNLOAD_NAME

    val rawName = trimmed
        .substringAfterLast('/')
        .substringAfterLast('\\')
    val cleaned = buildString(rawName.length) {
        for (c in rawName) {
            if (c.code < 0x20 || c.code == 0x7F || c in FORBIDDEN_FILENAME_CHARS) continue
            append(c)
        }
    }.trim()

    if (cleaned.isEmpty() || cleaned == "." || cleaned == "..") {
        return DEFAULT_WEBUI_DOWNLOAD_NAME
    }
    if (cleaned.length <= MAX_DOWNLOAD_FILENAME_LENGTH) return cleaned

    val dotIndex = cleaned.lastIndexOf('.')
    val extLength = cleaned.length - dotIndex
    val truncated = if (dotIndex > 0 && extLength in 2..MAX_PRESERVED_EXTENSION_LENGTH) {
        val baseLimit = MAX_DOWNLOAD_FILENAME_LENGTH - extLength
        cleaned.substring(0, baseLimit) + cleaned.substring(dotIndex)
    } else {
        cleaned.take(MAX_DOWNLOAD_FILENAME_LENGTH)
    }.trim()
    return if (truncated.isEmpty() || truncated == "." || truncated == "..") {
        DEFAULT_WEBUI_DOWNLOAD_NAME
    } else {
        truncated
    }
}

fun resolveWebUIDownloadMimeType(fileName: String, providedMimeType: String?): String =
    providedMimeType?.trim()?.takeIf { it.isNotEmpty() }
        ?: URLConnection.guessContentTypeFromName(fileName)
        ?: "application/octet-stream"

/** Streams [source] into [output] in chunks, reporting the running total. */
fun writeWebUIDownload(
    source: InputStream,
    output: OutputStream,
    onBytesWritten: (Long) -> Unit = {},
): Long {
    output.buffered(64 * 1024).use { bufferedOutput ->
        val buffer = ByteArray(8 * 1024)
        var total = 0L
        while (true) {
            val read = source.read(buffer)
            if (read == -1) break
            bufferedOutput.write(buffer, 0, read)
            total += read
            onBytesWritten(total)
        }
        bufferedOutput.flush()
        return total
    }
}
