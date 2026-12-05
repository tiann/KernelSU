package me.weishu.kernelsu.webui.bridge.file

import android.webkit.JavascriptInterface
import me.weishu.kernelsu.webui.platform.WebUIFile
import me.weishu.kernelsu.webui.platform.WebUIFileSystem
import me.weishu.kernelsu.webui.platform.WebUIRandomAccessFile
import java.io.InputStream
import java.io.OutputStream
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
class KsuIO(private val fileSystem: WebUIFileSystem) {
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

    internal fun registerInput(stream: ManagedInputStream): String {
        val id = java.util.UUID.randomUUID().toString()
        openInputStreams[id] = stream
        return id
    }

    internal fun registerOutput(stream: OutputStream): String {
        val id = java.util.UUID.randomUUID().toString()
        openOutputStreams[id] = stream
        return id
    }

    internal fun input(id: String): ManagedInputStream? = openInputStreams[id]

    internal fun output(id: String): OutputStream? = openOutputStreams[id]

    internal fun removeInput(id: String): ManagedInputStream? = openInputStreams.remove(id)

    internal fun removeOutput(id: String): OutputStream? = openOutputStreams.remove(id)

    internal fun pruneInputs(close: (ManagedInputStream) -> Unit) {
        while (true) {
            val entry = openInputStreams.entries.firstOrNull() ?: break
            if (!openInputStreams.remove(entry.key, entry.value)) continue
            close(entry.value)
        }
    }

    internal fun pruneOutputs(close: (OutputStream) -> Unit) {
        while (true) {
            val entry = openOutputStreams.entries.firstOrNull() ?: break
            if (!openOutputStreams.remove(entry.key, entry.value)) continue
            close(entry.value)
        }
    }

    /** Closes every stream this window opened. Another window's streams are not affected. */
    fun destroy() {
        fileInputStream.closeAll()
        fileOutputStream.closeAll()
        randomAccessFile.closeAll()
    }

    internal fun canOpenStream(): Boolean =
        openInputStreams.size + openOutputStreams.size < MAX_OPEN_STREAMS

    companion object {
        private const val KSU_IO_VERSION = 1
        private const val MAX_OPEN_STREAMS = 50
    }
}
