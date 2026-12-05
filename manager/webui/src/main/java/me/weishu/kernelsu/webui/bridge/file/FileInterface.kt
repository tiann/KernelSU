package me.weishu.kernelsu.webui.bridge.file

import android.util.Log
import android.webkit.JavascriptInterface
import me.weishu.kernelsu.webui.platform.WebUIFile
import me.weishu.kernelsu.webui.util.Json
import me.weishu.kernelsu.webui.util.JsonElement
import java.io.BufferedOutputStream

class FileInterface(private val path: String, private val io: KsuIO) {
    private val file: WebUIFile = io.openFile(path)

    @JavascriptInterface
    fun exists(): Boolean = runCatching { file.exists() }.getOrDefault(false)

    @JavascriptInterface
    fun isFile(): Boolean = runCatching { file.isFile() }.getOrDefault(false)

    @JavascriptInterface
    fun isDirectory(): Boolean = runCatching { file.isDirectory() }.getOrDefault(false)

    @JavascriptInterface
    fun canRead(): Boolean = runCatching { file.canRead() }.getOrDefault(false)

    @JavascriptInterface
    fun canWrite(): Boolean = runCatching { file.canWrite() }.getOrDefault(false)

    @JavascriptInterface
    fun canExecute(): Boolean = runCatching { file.canExecute() }.getOrDefault(false)

    @JavascriptInterface
    fun createNewFile(): Boolean = runCatching { file.createNewFile() }.getOrDefault(false)

    @JavascriptInterface
    fun delete(): Boolean = runCatching { file.delete() }.getOrDefault(false)

    @JavascriptInterface
    fun deleteRecursive(): Boolean = runCatching { file.deleteRecursive() }.getOrDefault(false)

    @JavascriptInterface
    fun mkdir(): Boolean = runCatching { file.mkdir() }.getOrDefault(false)

    @JavascriptInterface
    fun mkdirs(): Boolean = runCatching { file.mkdirs() }.getOrDefault(false)

    @JavascriptInterface
    fun renameTo(destPath: String): Boolean =
        runCatching { file.renameTo(io.openFile(destPath)) }.getOrDefault(false)

    @JavascriptInterface
    fun list(): String = runCatching {
        val names = file.list()?.toList() ?: emptyList()
        JsonElement.Arr(names.map { Json.string(it) }).toJsonString()
    }.getOrElse { "[]" }

    @JavascriptInterface
    fun listFiles(): String = runCatching {
        val paths = file.listFiles()?.map { it.absolutePath } ?: emptyList()
        JsonElement.Arr(paths.map { Json.string(it) }).toJsonString()
    }.getOrElse { "[]" }

    @JavascriptInterface
    fun length(): Long = runCatching { file.length() }.getOrDefault(-1L)

    @JavascriptInterface
    fun lastModified(): Long = runCatching { file.lastModified() }.getOrDefault(-1L)

    @JavascriptInterface
    fun setLastModified(time: Long): Boolean = runCatching { file.setLastModified(time) }.getOrDefault(false)

    @JavascriptInterface
    fun getAbsolutePath(): String = runCatching { file.absolutePath }.getOrDefault(path)

    @JavascriptInterface
    fun getCanonicalPath(): String = runCatching { file.canonicalPath }.getOrDefault(path)

    @JavascriptInterface
    fun getParent(): String? = runCatching { file.parent }.getOrNull()

    @JavascriptInterface
    fun getPath(): String = path

    @JavascriptInterface
    fun getName(): String = runCatching { file.name }.getOrDefault("")

    @JavascriptInterface
    fun isHidden(): Boolean = runCatching { file.isHidden }.getOrDefault(false)

    @JavascriptInterface
    fun isBlock(): Boolean = runCatching { file.isBlock }.getOrDefault(false)

    @JavascriptInterface
    fun isCharacter(): Boolean = runCatching { file.isCharacter }.getOrDefault(false)

    @JavascriptInterface
    fun isSymlink(): Boolean = runCatching { file.isSymlink }.getOrDefault(false)

    @JavascriptInterface
    fun createNewSymlink(target: String): Boolean = runCatching { file.createNewSymlink(target) }.getOrDefault(false)

    @JavascriptInterface
    fun createNewLink(existing: String): Boolean = runCatching { file.createNewLink(existing) }.getOrDefault(false)

    @JavascriptInterface
    fun clear(): Boolean = runCatching { file.clear() }.getOrDefault(false)

    @JavascriptInterface
    fun setReadOnly(): Boolean = runCatching { file.setReadOnly() }.getOrDefault(false)

    @JavascriptInterface
    fun setReadable(readable: Boolean, ownerOnly: Boolean): Boolean =
        runCatching { file.setReadable(readable, ownerOnly) }.getOrDefault(false)

    @JavascriptInterface
    fun setWritable(writable: Boolean, ownerOnly: Boolean): Boolean =
        runCatching { file.setWritable(writable, ownerOnly) }.getOrDefault(false)

    @JavascriptInterface
    fun setExecutable(executable: Boolean, ownerOnly: Boolean): Boolean =
        runCatching { file.setExecutable(executable, ownerOnly) }.getOrDefault(false)

    @JavascriptInterface
    fun getFreeSpace(): Long = runCatching { file.freeSpace }.getOrDefault(-1L)

    @JavascriptInterface
    fun getTotalSpace(): Long = runCatching { file.totalSpace }.getOrDefault(-1L)

    @JavascriptInterface
    fun getUsableSpace(): Long = runCatching { file.usableSpace }.getOrDefault(-1L)

    @JavascriptInterface
    fun newInputStream(): String {
        return runCatching {
            if (!io.canOpenStream()) {
                Log.w(TAG, "newInputStream rejected: too many open streams")
                return ""
            }
            io.registerInput(ManagedInputStream(io.openInputStream(path)))
        }.onFailure { Log.e(TAG, "newInputStream failed", it) }.getOrElse { "" }
    }

    @JavascriptInterface
    fun newOutputStream(append: Boolean): String {
        return runCatching {
            if (!io.canOpenStream()) {
                Log.w(TAG, "newOutputStream rejected: too many open streams")
                return ""
            }
            val stream = io.openOutputStream(path, append)
            io.registerOutput(BufferedOutputStream(stream, ManagedInputStream.MAX_CHUNK_SIZE))
        }.onFailure { Log.e(TAG, "newOutputStream failed", it) }.getOrElse { "" }
    }

    @JavascriptInterface
    fun newOutputStream(): String = newOutputStream(false)

    override fun toString(): String = path
}
