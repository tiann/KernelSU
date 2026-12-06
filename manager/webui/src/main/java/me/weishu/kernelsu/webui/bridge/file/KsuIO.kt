package me.weishu.kernelsu.webui.bridge.file

import android.util.Log
import android.webkit.JavascriptInterface
import me.weishu.kernelsu.webui.platform.WebUIFile
import me.weishu.kernelsu.webui.platform.WebUIFileSystem
import me.weishu.kernelsu.webui.platform.WebUIRandomAccessFile
import java.io.BufferedOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

internal const val TAG = "KsuIO"

/**
 * The ksu.io() object, one per WebUI window.
 *
 * Every stream and file handle is owned by this instance, so closing one window never touches
 * another window's handles. The JavaScript contract is unchanged: ksu.io() still returns an object
 * with the same members, resolved on the returned object rather than on a global.
 */
@Suppress("FunctionName")
internal class KsuIO(private val fileSystem: WebUIFileSystem) {
    private val streamLock = Any()
    private var closed = false
    private val openInputStreams = ConcurrentHashMap<String, ManagedInputStream>()
    private val openOutputStreams = ConcurrentHashMap<String, OutputStream>()

    private val fileOutputStream = FileOutputStreamInterface(this)
    private val fileInputStream = FileInputStreamInterface(this)
    private val randomAccessFile = RandomAccessFileInterface(this)

    @JavascriptInterface
    fun version(): Int = KSU_IO_VERSION

    @JavascriptInterface
    fun File(path: String): FileInterface = FileInterface(path, this)

    @JavascriptInterface
    fun FileInputStream(): FileInputStreamInterface = fileInputStream

    @JavascriptInterface
    fun FileOutputStream(): FileOutputStreamInterface = fileOutputStream

    @JavascriptInterface
    fun RandomAccessFile(): RandomAccessFileInterface = randomAccessFile

    internal fun openFile(path: String): WebUIFile = fileSystem.file(path)

    internal fun openInputStream(path: String): InputStream = fileSystem.openInputStream(path)

    internal fun openOutputStream(path: String, append: Boolean): OutputStream =
        fileSystem.openOutputStream(path, append)

    internal fun openRandomAccess(path: String, mode: String): WebUIRandomAccessFile =
        fileSystem.openRandomAccess(path, mode)

    internal fun openAndRegisterInput(path: String): String? {
        if (!canOpenStream()) return null
        val raw = openInputStream(path)
        val managed = try {
            ManagedInputStream(raw)
        } catch (throwable: Throwable) {
            closeOnRollback(raw, throwable)
            throw throwable
        }
        val id = UUID.randomUUID().toString()
        val registered = synchronized(streamLock) {
            if (closed || openInputStreams.size + openOutputStreams.size >= MAX_OPEN_STREAMS) {
                false
            } else {
                openInputStreams[id] = managed
                true
            }
        }
        if (!registered) {
            closeQuietly(managed, "Could not close rejected input stream")
            return null
        }
        return id
    }

    internal fun openAndRegisterOutput(path: String, append: Boolean): String? {
        if (!canOpenStream()) return null
        val raw = openOutputStream(path, append)
        val buffered = try {
            BufferedOutputStream(raw, ManagedInputStream.MAX_CHUNK_SIZE)
        } catch (throwable: Throwable) {
            closeOnRollback(raw, throwable)
            throw throwable
        }
        val id = UUID.randomUUID().toString()
        val registered = synchronized(streamLock) {
            if (closed || openInputStreams.size + openOutputStreams.size >= MAX_OPEN_STREAMS) {
                false
            } else {
                openOutputStreams[id] = buffered
                true
            }
        }
        if (!registered) {
            closeQuietly(buffered, "Could not close rejected output stream")
            return null
        }
        return id
    }

    internal fun input(id: String): ManagedInputStream? = openInputStreams[id]

    internal fun output(id: String): OutputStream? = openOutputStreams[id]

    internal fun removeInput(id: String): ManagedInputStream? =
        synchronized(streamLock) { openInputStreams.remove(id) }

    internal fun removeOutput(id: String): OutputStream? =
        synchronized(streamLock) { openOutputStreams.remove(id) }

    internal fun pruneInputs(close: (ManagedInputStream) -> Unit) {
        val snapshot = synchronized(streamLock) {
            openInputStreams.values.toList().also { openInputStreams.clear() }
        }
        snapshot.forEach(close)
    }

    internal fun pruneOutputs(close: (OutputStream) -> Unit) {
        val snapshot = synchronized(streamLock) {
            openOutputStreams.values.toList().also { openOutputStreams.clear() }
        }
        snapshot.forEach(close)
    }

    /** Closes every stream this window opened. Another window's streams are not affected. */
    fun destroy() {
        synchronized(streamLock) { closed = true }
        fileInputStream.closeAll()
        fileOutputStream.closeAll()
        randomAccessFile.closeAll()
    }

    internal fun canOpenStream(): Boolean = synchronized(streamLock) {
        !closed && openInputStreams.size + openOutputStreams.size < MAX_OPEN_STREAMS
    }

    private fun closeOnRollback(closeable: AutoCloseable, cause: Throwable) {
        try {
            closeable.close()
        } catch (closeError: IOException) {
            cause.addSuppressed(closeError)
        }
    }

    private fun closeQuietly(closeable: AutoCloseable, reason: String) {
        try {
            closeable.close()
        } catch (error: IOException) {
            Log.w(TAG, reason, error)
        }
    }

    companion object {
        private const val KSU_IO_VERSION = 1
        private const val MAX_OPEN_STREAMS = 50
    }
}
