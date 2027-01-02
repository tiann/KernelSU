package me.weishu.kernelsu.webui.bridge.file

import android.util.Log
import android.webkit.JavascriptInterface
import me.weishu.kernelsu.webui.platform.WebUIRandomAccessFile
import java.io.IOException
import java.util.Base64
import java.util.concurrent.ConcurrentHashMap

internal class RandomAccessFileInterface(private val io: KsuIO) {
    companion object {
        private const val MAX_OPEN_FILES = 30
    }

    private val lock = Any()
    private var closed = false
    private val openFiles = ConcurrentHashMap<String, WebUIRandomAccessFile>()

    @JavascriptInterface
    fun open(path: String, mode: String): String = runCatching {
        val canOpen = synchronized(lock) { !closed && openFiles.size < MAX_OPEN_FILES }
        if (!canOpen) {
            Log.w(TAG, "RandomAccessFile open rejected: closed or too many open files")
            return ""
        }
        val raf = io.openRandomAccess(path, mode)
        val id = java.util.UUID.randomUUID().toString()
        val registered = synchronized(lock) {
            if (closed || openFiles.size >= MAX_OPEN_FILES) {
                false
            } else {
                openFiles[id] = raf
                true
            }
        }
        if (!registered) {
            try {
                raf.close()
            } catch (error: IOException) {
                Log.w(TAG, "Could not close rejected RandomAccessFile", error)
            }
            Log.w(TAG, "RandomAccessFile open rejected: closed or too many open files")
            return ""
        }
        id
    }.onFailure { Log.e(TAG, "RandomAccessFile open failed", it) }.getOrElse { "" }

    @JavascriptInterface
    fun read(id: String): Int = runCatching {
        val raf = openFiles[id] ?: return -1
        synchronized(raf) { raf.read() }
    }.onFailure { Log.e(TAG, "RandomAccessFile read() failed", it) }.getOrElse { -1 }

    @JavascriptInterface
    fun readBytes(id: String, len: Int): String = runCatching {
        if (len <= 0) return ""
        val raf = openFiles[id] ?: return ""
        val buffer = ByteArray(len.coerceAtMost(ManagedInputStream.MAX_CHUNK_SIZE))
        val bytesRead = synchronized(raf) { raf.read(buffer) }
        if (bytesRead > 0) Base64.getEncoder().encodeToString(buffer.copyOf(bytesRead)) else ""
    }.onFailure { Log.e(TAG, "RandomAccessFile readBytes failed", it) }.getOrElse { "" }

    @JavascriptInterface
    fun readBoolean(id: String): Boolean = runCatching {
        val raf = openFiles[id] ?: return false
        synchronized(raf) { raf.readBoolean() }
    }.onFailure { Log.e(TAG, "RandomAccessFile readBoolean failed", it) }.getOrElse { false }

    @JavascriptInterface
    fun readByte(id: String): Byte = runCatching {
        val raf = openFiles[id] ?: return 0
        synchronized(raf) { raf.readByte() }
    }.onFailure { Log.e(TAG, "RandomAccessFile readByte failed", it) }.getOrElse { 0 }

    @JavascriptInterface
    fun readInt(id: String): Int = runCatching {
        val raf = openFiles[id] ?: return 0
        synchronized(raf) { raf.readInt() }
    }.onFailure { Log.e(TAG, "RandomAccessFile readInt failed", it) }.getOrElse { 0 }

    @JavascriptInterface
    fun readLong(id: String): Long = runCatching {
        val raf = openFiles[id] ?: return 0L
        synchronized(raf) { raf.readLong() }
    }.onFailure { Log.e(TAG, "RandomAccessFile readLong failed", it) }.getOrElse { 0L }

    @JavascriptInterface
    fun readShort(id: String): Short = runCatching {
        val raf = openFiles[id] ?: return 0.toShort()
        synchronized(raf) { raf.readShort() }
    }.onFailure { Log.e(TAG, "RandomAccessFile readShort failed", it) }.getOrElse { 0.toShort() }

    @JavascriptInterface
    fun readFloat(id: String): Float = runCatching {
        val raf = openFiles[id] ?: return 0f
        synchronized(raf) { raf.readFloat() }
    }.onFailure { Log.e(TAG, "RandomAccessFile readFloat failed", it) }.getOrElse { 0f }

    @JavascriptInterface
    fun readDouble(id: String): Double = runCatching {
        val raf = openFiles[id] ?: return 0.0
        synchronized(raf) { raf.readDouble() }
    }.onFailure { Log.e(TAG, "RandomAccessFile readDouble failed", it) }.getOrElse { 0.0 }

    @JavascriptInterface
    fun readUTF(id: String): String = runCatching {
        val raf = openFiles[id] ?: return ""
        synchronized(raf) { raf.readUTF() }
    }.onFailure { Log.e(TAG, "RandomAccessFile readUTF failed", it) }.getOrElse { "" }

    @JavascriptInterface
    fun readLine(id: String): String? = runCatching {
        val raf = openFiles[id] ?: return null
        synchronized(raf) { raf.readLine() }
    }.onFailure { Log.e(TAG, "RandomAccessFile readLine failed", it) }.getOrNull()

    @JavascriptInterface
    fun write(id: String, b: Int): Unit = runCatching {
        val raf = openFiles[id] ?: return
        synchronized(raf) { raf.write(b) }
    }.onFailure { Log.e(TAG, "RandomAccessFile write failed", it) }.getOrDefault(Unit)

    @JavascriptInterface
    fun writeBase64(id: String, data: String): Unit = runCatching {
        val raf = openFiles[id] ?: return
        val bytes = Base64.getMimeDecoder().decode(data)
        synchronized(raf) { raf.write(bytes) }
    }.onFailure { Log.e(TAG, "RandomAccessFile writeBase64 failed", it) }.getOrDefault(Unit)

    @JavascriptInterface
    fun writeBoolean(id: String, v: Boolean): Unit = runCatching {
        val raf = openFiles[id] ?: return
        synchronized(raf) { raf.writeBoolean(v) }
    }.onFailure { Log.e(TAG, "RandomAccessFile writeBoolean failed", it) }.getOrDefault(Unit)

    @JavascriptInterface
    fun writeByte(id: String, v: Int): Unit = runCatching {
        val raf = openFiles[id] ?: return
        synchronized(raf) { raf.writeByte(v) }
    }.onFailure { Log.e(TAG, "RandomAccessFile writeByte failed", it) }.getOrDefault(Unit)

    @JavascriptInterface
    fun writeInt(id: String, v: Int): Unit = runCatching {
        val raf = openFiles[id] ?: return
        synchronized(raf) { raf.writeInt(v) }
    }.onFailure { Log.e(TAG, "RandomAccessFile writeInt failed", it) }.getOrDefault(Unit)

    @JavascriptInterface
    fun writeLong(id: String, v: Long): Unit = runCatching {
        val raf = openFiles[id] ?: return
        synchronized(raf) { raf.writeLong(v) }
    }.onFailure { Log.e(TAG, "RandomAccessFile writeLong failed", it) }.getOrDefault(Unit)

    @JavascriptInterface
    fun writeShort(id: String, v: Int): Unit = runCatching {
        val raf = openFiles[id] ?: return
        synchronized(raf) { raf.writeShort(v) }
    }.onFailure { Log.e(TAG, "RandomAccessFile writeShort failed", it) }.getOrDefault(Unit)

    @JavascriptInterface
    fun writeFloat(id: String, v: Float): Unit = runCatching {
        val raf = openFiles[id] ?: return
        synchronized(raf) { raf.writeFloat(v) }
    }.onFailure { Log.e(TAG, "RandomAccessFile writeFloat failed", it) }.getOrDefault(Unit)

    @JavascriptInterface
    fun writeDouble(id: String, v: Double): Unit = runCatching {
        val raf = openFiles[id] ?: return
        synchronized(raf) { raf.writeDouble(v) }
    }.onFailure { Log.e(TAG, "RandomAccessFile writeDouble failed", it) }.getOrDefault(Unit)

    @JavascriptInterface
    fun writeUTF(id: String, str: String): Unit = runCatching {
        val raf = openFiles[id] ?: return
        synchronized(raf) { raf.writeUTF(str) }
    }.onFailure { Log.e(TAG, "RandomAccessFile writeUTF failed", it) }.getOrDefault(Unit)

    @JavascriptInterface
    fun seek(id: String, pos: Long): Boolean = runCatching {
        val raf = openFiles[id] ?: return false
        synchronized(raf) { raf.seek(pos) }
        true
    }.onFailure { Log.e(TAG, "RandomAccessFile seek failed", it) }.getOrElse { false }

    @JavascriptInterface
    fun getFilePointer(id: String): Long = runCatching {
        val raf = openFiles[id] ?: return -1L
        synchronized(raf) { raf.filePointer }
    }.onFailure { Log.e(TAG, "RandomAccessFile getFilePointer failed", it) }.getOrElse { -1L }

    @JavascriptInterface
    fun length(id: String): Long = runCatching {
        val raf = openFiles[id] ?: return -1L
        synchronized(raf) { raf.length() }
    }.onFailure { Log.e(TAG, "RandomAccessFile length failed", it) }.getOrElse { -1L }

    @JavascriptInterface
    fun setLength(id: String, newLength: Long): Boolean = runCatching {
        val raf = openFiles[id] ?: return false
        synchronized(raf) { raf.setLength(newLength) }
        true
    }.onFailure { Log.e(TAG, "RandomAccessFile setLength failed", it) }.getOrElse { false }

    @JavascriptInterface
    fun close(id: String): Boolean {
        val raf = synchronized(lock) { openFiles.remove(id) } ?: return false
        return runCatching {
            synchronized(raf) { raf.close() }
            true
        }.onFailure { Log.e(TAG, "RandomAccessFile close failed", it) }.getOrElse { false }
    }

    fun closeAll() {
        val snapshot = synchronized(lock) {
            closed = true
            openFiles.entries.map { it.key to it.value }.also { openFiles.clear() }
        }
        snapshot.forEach { entry ->
            val id = entry.first
            val raf = entry.second
            runCatching { synchronized(raf) { raf.close() } }
                .onFailure { Log.e(TAG, "closeAll failed for $id", it) }
        }
    }
}
