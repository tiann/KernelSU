package me.weishu.kernelsu.ui.util

import android.content.ContentValues
import android.content.Context
import android.os.Environment
import android.provider.MediaStore
import java.io.IOException
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * Saves a log to Downloads through MediaStore. Direct file writes to public storage are
 * rejected under scoped storage.
 */
internal fun saveLogToDownloads(
    context: Context,
    fileNamePrefix: String,
    content: String,
): String {
    val format = SimpleDateFormat("yyyy-MM-dd-HH-mm-ss", Locale.getDefault())
    val fileName = "${fileNamePrefix}_${format.format(Date())}.log"
    val resolver = context.contentResolver
    val values = ContentValues().apply {
        put(MediaStore.Downloads.DISPLAY_NAME, fileName)
        put(MediaStore.Downloads.MIME_TYPE, "text/plain")
        put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
        put(MediaStore.Downloads.IS_PENDING, 1)
    }
    val uri = resolver.insert(
        MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY),
        values,
    ) ?: throw IOException("Failed to create log file")
    try {
        val output = resolver.openOutputStream(uri)
            ?: throw IOException("Failed to open log file")
        output.bufferedWriter(Charsets.UTF_8).use { writer ->
            writer.write(content)
        }
        val published = ContentValues().apply {
            put(MediaStore.Downloads.IS_PENDING, 0)
        }
        if (resolver.update(uri, published, null, null) != 1) {
            throw IOException("Failed to publish log file")
        }
    } catch (e: Throwable) {
        runCatching { resolver.delete(uri, null, null) }
        throw e
    }
    val displayName = runCatching { uri.getFileName(context) }.getOrNull() ?: fileName
    return "${Environment.DIRECTORY_DOWNLOADS}/$displayName"
}
