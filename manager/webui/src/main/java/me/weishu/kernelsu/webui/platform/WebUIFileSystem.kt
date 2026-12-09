package me.weishu.kernelsu.webui.platform

import android.util.Log
import com.topjohnwu.superuser.Shell
import com.topjohnwu.superuser.io.SuFile
import com.topjohnwu.superuser.io.SuFileInputStream
import com.topjohnwu.superuser.io.SuRandomAccessFile
import java.io.Closeable
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

/** Creates one independent file system view per WebUI window. */
interface WebUIFileSystemFactory {
    fun openSession(): WebUIFileSystem
}

/**
 * The file operations a WebUI window performs, independent of how they are actually backed (root
 * shell, in-memory fake, ...). Closing the session releases the underlying shells exactly once.
 */
interface WebUIFileSystem : Closeable {
    fun canonicalize(path: String): String?
    fun openAssetInputStream(path: String): InputStream
    fun file(path: String): WebUIFile
    fun openInputStream(path: String): InputStream
    fun openOutputStream(path: String, append: Boolean): OutputStream
    fun openRandomAccess(path: String, mode: String): WebUIRandomAccessFile
}

/** The subset of file metadata and stream operations exposed to `ksu.io().File(...)`. */
interface WebUIFile : Closeable {
    fun exists(): Boolean
    fun isFile(): Boolean
    fun isDirectory(): Boolean
    fun canRead(): Boolean
    fun canWrite(): Boolean
    fun canExecute(): Boolean
    fun createNewFile(): Boolean
    fun delete(): Boolean
    fun deleteRecursive(): Boolean
    fun mkdir(): Boolean
    fun mkdirs(): Boolean
    fun renameTo(dest: WebUIFile): Boolean
    fun list(): Array<String>?
    fun listFiles(): Array<WebUIFile>?
    fun length(): Long
    fun lastModified(): Long
    fun setLastModified(time: Long): Boolean
    val absolutePath: String
    val canonicalPath: String
    val parent: String?
    val name: String
    val isHidden: Boolean
    val isBlock: Boolean
    val isCharacter: Boolean
    val isSymlink: Boolean
    fun createNewSymlink(target: String): Boolean
    fun createNewLink(existing: String): Boolean
    fun clear(): Boolean
    fun setReadOnly(): Boolean
    fun setReadable(readable: Boolean, ownerOnly: Boolean): Boolean
    fun setWritable(writable: Boolean, ownerOnly: Boolean): Boolean
    fun setExecutable(executable: Boolean, ownerOnly: Boolean): Boolean
    val freeSpace: Long
    val totalSpace: Long
    val usableSpace: Long
    fun newInputStream(): InputStream
    fun newOutputStream(append: Boolean): OutputStream
}

/** The subset of random-access operations exposed to `ksu.io().RandomAccessFile(...)`. */
interface WebUIRandomAccessFile : Closeable {
    fun read(): Int
    fun read(buffer: ByteArray): Int
    fun readBoolean(): Boolean
    fun readByte(): Byte
    fun readInt(): Int
    fun readLong(): Long
    fun readShort(): Short
    fun readFloat(): Float
    fun readDouble(): Double
    fun readUTF(): String
    fun readLine(): String?
    fun write(b: Int)
    fun write(buffer: ByteArray)
    fun writeBoolean(v: Boolean)
    fun writeByte(v: Int)
    fun writeInt(v: Int)
    fun writeLong(v: Long)
    fun writeShort(v: Int)
    fun writeFloat(v: Float)
    fun writeDouble(v: Double)
    fun writeUTF(str: String)
    fun seek(pos: Long)
    val filePointer: Long
    fun length(): Long
    fun setLength(newLength: Long)
    override fun close()
}

/** A [WebUIFile] backed by a libsu [SuFile] bound to a session shell. */
internal class SuLocalFile(val suFile: SuFile) : WebUIFile {
    override fun exists(): Boolean = suFile.exists()
    override fun isFile(): Boolean = suFile.isFile
    override fun isDirectory(): Boolean = suFile.isDirectory
    override fun canRead(): Boolean = suFile.canRead()
    override fun canWrite(): Boolean = suFile.canWrite()
    override fun canExecute(): Boolean = suFile.canExecute()
    override fun createNewFile(): Boolean = suFile.createNewFile()
    override fun delete(): Boolean = suFile.delete()
    override fun deleteRecursive(): Boolean = suFile.deleteRecursive()
    override fun mkdir(): Boolean = suFile.mkdir()
    override fun mkdirs(): Boolean = suFile.mkdirs()
    override fun renameTo(dest: WebUIFile): Boolean {
        val target = (dest as? SuLocalFile)?.suFile ?: SuFile(dest.absolutePath)
        return suFile.renameTo(target)
    }

    override fun list(): Array<String>? = suFile.list()
    override fun listFiles(): Array<WebUIFile>? =
        suFile.listFiles()?.map { SuLocalFile(it) }?.toTypedArray()

    override fun length(): Long = suFile.length()
    override fun lastModified(): Long = suFile.lastModified()
    override fun setLastModified(time: Long): Boolean = suFile.setLastModified(time)
    override val absolutePath: String get() = suFile.absolutePath
    override val canonicalPath: String get() = suFile.canonicalPath
    override val parent: String? get() = suFile.parent
    override val name: String get() = suFile.name
    override val isHidden: Boolean get() = suFile.isHidden
    override val isBlock: Boolean get() = suFile.isBlock
    override val isCharacter: Boolean get() = suFile.isCharacter
    override val isSymlink: Boolean get() = suFile.isSymlink
    override fun createNewSymlink(target: String): Boolean = suFile.createNewSymlink(target)
    override fun createNewLink(existing: String): Boolean = suFile.createNewLink(existing)
    override fun clear(): Boolean = suFile.clear()
    override fun setReadOnly(): Boolean = suFile.setReadOnly()
    override fun setReadable(readable: Boolean, ownerOnly: Boolean): Boolean =
        suFile.setReadable(readable, ownerOnly)

    override fun setWritable(writable: Boolean, ownerOnly: Boolean): Boolean =
        suFile.setWritable(writable, ownerOnly)

    override fun setExecutable(executable: Boolean, ownerOnly: Boolean): Boolean =
        suFile.setExecutable(executable, ownerOnly)

    override val freeSpace: Long get() = suFile.freeSpace
    override val totalSpace: Long get() = suFile.totalSpace
    override val usableSpace: Long get() = suFile.usableSpace
    override fun newInputStream(): InputStream = suFile.newInputStream()
    override fun newOutputStream(append: Boolean): OutputStream = suFile.newOutputStream(append)
    override fun close() = Unit
}

/** A [WebUIRandomAccessFile] backed by a libsu [SuRandomAccessFile]. */
internal class SuLocalRandomAccessFile(private val raf: SuRandomAccessFile) : WebUIRandomAccessFile {
    override fun read(): Int = raf.read()
    override fun read(buffer: ByteArray): Int = raf.read(buffer)
    override fun readBoolean(): Boolean = raf.readBoolean()
    override fun readByte(): Byte = raf.readByte()
    override fun readInt(): Int = raf.readInt()
    override fun readLong(): Long = raf.readLong()
    override fun readShort(): Short = raf.readShort()
    override fun readFloat(): Float = raf.readFloat()
    override fun readDouble(): Double = raf.readDouble()
    override fun readUTF(): String = raf.readUTF()
    override fun readLine(): String? = raf.readLine()
    override fun write(b: Int) = raf.write(b)
    override fun write(buffer: ByteArray) = raf.write(buffer)
    override fun writeBoolean(v: Boolean) = raf.writeBoolean(v)
    override fun writeByte(v: Int) = raf.writeByte(v)
    override fun writeInt(v: Int) = raf.writeInt(v)
    override fun writeLong(v: Long) = raf.writeLong(v)
    override fun writeShort(v: Int) = raf.writeShort(v)
    override fun writeFloat(v: Float) = raf.writeFloat(v)
    override fun writeDouble(v: Double) = raf.writeDouble(v)
    override fun writeUTF(str: String) = raf.writeUTF(str)
    override fun seek(pos: Long) = raf.seek(pos)
    override val filePointer: Long get() = raf.filePointer
    override fun length(): Long = raf.length()
    override fun setLength(newLength: Long) = raf.setLength(newLength)
    override fun close() = raf.close()
}

/**
 * A [WebUIFileSystem] that runs file I/O through libsu shells.
 *
 * The asset shell is created eagerly because it is used immediately for serving the page; the I/O
 * shell is created lazily on first file access. A lock plus a closed flag makes `close` idempotent
 * and rejects new shell creation after close, so a window can never resurrect a closed file system.
 */
class LibsuFileSystemFactory(
    private val shellBackend: WebUIShellBackend,
) : WebUIFileSystemFactory {
    override fun openSession(): WebUIFileSystem = LibsuFileSystem(shellBackend)
}

internal class LibsuFileSystem(
    private val shellBackend: WebUIShellBackend,
) : WebUIFileSystem {
    private val lock = Any()
    private var closed = false
    private val assetShell: Shell = shellBackend.openManagedShell(globalMnt = true)
    private var ioShell: Shell? = null

    private fun requireAssetShell(): Shell = synchronized(lock) {
        check(!closed) { "WebUIFileSystem is closed" }
        assetShell
    }

    private fun acquireIoShell(): Shell {
        synchronized(lock) {
            check(!closed) { "WebUIFileSystem is closed" }
            ioShell?.let { return it }
        }
        val newShell = shellBackend.openManagedShell(globalMnt = true)
        var existing: Shell? = null
        var wasClosed = false
        synchronized(lock) {
            if (closed) {
                wasClosed = true
            } else {
                existing = ioShell
                if (existing == null) {
                    ioShell = newShell
                    return newShell
                }
            }
        }
        closeShellSafely(newShell)
        if (wasClosed) {
            throw IllegalStateException("WebUIFileSystem is closed")
        }
        return existing!!
    }

    override fun canonicalize(path: String): String? {
        val shell = runCatching { requireAssetShell() }.getOrNull() ?: return null
        return runCatching { SuFile(path).also { it.shell = shell }.canonicalPath }.getOrNull()
    }

    override fun openAssetInputStream(path: String): InputStream {
        val shell = requireAssetShell()
        return SuFileInputStream.open(SuFile(path).also { it.shell = shell })
    }

    override fun file(path: String): WebUIFile {
        val shell = acquireIoShell()
        return SuLocalFile(SuFile(path).also { it.shell = shell })
    }

    override fun openInputStream(path: String): InputStream = file(path).newInputStream()

    override fun openOutputStream(path: String, append: Boolean): OutputStream =
        file(path).newOutputStream(append)

    override fun openRandomAccess(path: String, mode: String): WebUIRandomAccessFile {
        val shell = acquireIoShell()
        return SuLocalRandomAccessFile(SuRandomAccessFile.open(SuFile(path).also { it.shell = shell }, mode))
    }

    override fun close() {
        var asset: Shell? = null
        var io: Shell? = null
        synchronized(lock) {
            if (closed) return
            closed = true
            asset = assetShell
            io = ioShell
            ioShell = null
        }
        asset?.let(::closeShellSafely)
        io?.let(::closeShellSafely)
    }

    private fun closeShellSafely(shell: Shell) {
        try {
            shell.close()
        } catch (error: IOException) {
            Log.w(TAG, "Could not close WebUI shell", error)
        }
    }

    companion object {
        private const val TAG = "WebUIFileSystem"
    }
}
