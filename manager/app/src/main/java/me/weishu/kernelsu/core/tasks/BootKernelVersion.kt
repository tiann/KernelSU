package me.weishu.kernelsu.core.tasks

import me.weishu.kernelsu.core.utils.DataSourceChannel
import org.apache.commons.compress.compressors.lz4.BlockLZ4CompressorInputStream
import org.apache.commons.compress.compressors.lz4.FramedLZ4CompressorInputStream
import org.apache.commons.compress.compressors.xz.XZCompressorInputStream
import org.apache.commons.io.IOUtils
import org.apache.commons.io.input.BoundedInputStream
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.SequenceInputStream
import java.nio.ByteBuffer
import java.nio.channels.FileChannel
import java.nio.charset.StandardCharsets
import java.nio.file.StandardOpenOption
import java.util.Enumeration
import java.util.zip.GZIPInputStream

/**
 * Mirrors ksud's parse_kmi_from_boot: touches only the boot header plus the
 * kernel block to find the KMI (e.g. "android15-6.6").
 */
object BootKernelVersion {
    private const val BOOT_MAGIC = "ANDROID!"
    private const val HEADER_READ_SIZE = 64
    private const val INITIAL_KERNEL_PROBE = 1L shl 20
    private const val INITIAL_REMOTE_PROBE = 256L * 1024
    private const val REMOTE_PROBE_GROWTH = 4L
    private const val KMI_SCAN_OVERLAP = 64

    // Boot header total sizes per header version (android_bootimg layouts)
    private val HEADER_TOTAL_SIZE = mapOf(
        0L to 1632L,
        1L to 1648L,
        2L to 1660L,
        3L to 1580L,
        4L to 1584L,
    )

    private val kmiRegex = Regex("""(\d+\.\d+)(?:\S+)?(android\d+)(?:-(\d+))?""")

    /**
     * Mirrors ksud's KMI_GENERATIONS: KMIs whose ABI broke within one Android
     * release ship one module per KMI generation, named `<kmi>-kg<generation>`.
     */
    private val kmiGenerations = mapOf("android17-6.18" to listOf(5, 6))

    /** Mirrors ksud's format_kmi. */
    private fun formatKmi(androidVersion: String, kernelVersion: String, generation: Int?): String {
        val kmi = "$androidVersion-$kernelVersion"
        val generations = kmiGenerations[kmi] ?: return kmi
        val chosen = when (generation) {
            null -> generations.last()
            else -> generations.lastOrNull { it <= generation } ?: generations.first()
        }
        return "$kmi-kg$chosen"
    }

    /**
     * Mirrors ksud's is_16k_image: "-16k" if the arm64 Image at [offset] uses 16K
     * pages (header flags bits 1-2 == 2), which needs its own module build.
     * The banner can be readable inside compressed data, so the image may be compressed.
     */
    fun pageSizeSuffix(image: ByteArray, offset: Int): String {
        if (offset >= image.size) return ""
        val header = ByteArray(64)
        try {
            IOUtils.read(openKernel(image, offset), header)
        } catch (_: Exception) {
            return ""
        }
        if (!startsWithAt(header, 56, arm64Magic)) return ""
        return if ((header[24].toInt() shr 1) and 3 == 2) "-16k" else ""
    }

    private val arm64Magic = "ARMd".toByteArray()
    private val gzipMagic = byteArrayOf(0x1F, 0x8B.toByte())
    private val xzMagic = byteArrayOf(0xFD.toByte(), 0x37, 0x7A, 0x58, 0x5A, 0x00)
    private val lz4FrameMagic = byteArrayOf(0x04, 0x22, 0x4D, 0x18)
    private val lz4LegacyMagic = byteArrayOf(0x02, 0x21, 0x4C, 0x18)

    fun parseKmiFromBoot(file: File): String? {
        FileChannel.open(file.toPath(), StandardOpenOption.READ).use { channel ->
            val header = readRange(channel, 0, HEADER_READ_SIZE.toLong()) ?: return null
            val (kernelOffset, kernelSize) = bootKernelBlock(header) ?: return null

            var probeSize = minOf(INITIAL_KERNEL_PROBE, kernelSize.toLong())
            while (true) {
                val data = readRange(channel, kernelOffset.toLong(), probeSize) ?: return null
                parseKmi(data)?.let { return it }
                if (probeSize >= kernelSize) {
                    decompressPartial(data)?.let { parseKmi(it) }?.let { return it }
                    return null
                }
                probeSize = minOf(probeSize * 4, kernelSize.toLong())
            }
        }
    }

    /** Reads a boot image stream, including a decompressed ZIP entry. */
    fun parseKmiFromBoot(input: InputStream): String? {
        val stream = DataInputStream(input)
        val header = ByteArray(HEADER_READ_SIZE)
        if (IOUtils.read(stream, header) < header.size) return null
        val (kernelOffset, kernelSize) = bootKernelBlock(header) ?: return null
        IOUtils.skipFully(stream, kernelOffset.toLong() - header.size)

        var data = ByteArray(minOf(INITIAL_KERNEL_PROBE, kernelSize.toLong()).toInt())
        var previousSize = 0
        while (true) {
            stream.readFully(data, previousSize, data.size - previousSize)
            parseKmi(data)?.let { return it }
            decompressPartial(data)?.let { parseKmi(it) }?.let { return it }
            if (data.size >= kernelSize) return null
            previousSize = data.size
            data = data.copyOf(minOf(data.size.toLong() * 4, kernelSize.toLong()).toInt())
        }
    }

    /**
     * KMI from a range-readable channel (HTTP Range or local file), touching
     * only the boot header plus a small banner probe.
     */
    fun parseKmiFromBoot(channel: DataSourceChannel): String? {
        val maxSize = channel.size()
        var probeSize = minOf(INITIAL_REMOTE_PROBE, maxSize)
        while (true) {
            val data = channel.readFully(0, probeSize) ?: return null
            parseKmiFromBootData(data)?.let { return it }
            if (probeSize >= maxSize) return null
            probeSize = minOf(probeSize * REMOTE_PROBE_GROWTH, maxSize)
        }
    }

    /**
     * Parses a partial boot image prefix; [data] must start at offset 0.
     * [fromPrefixOffset] skips already-scanned bytes so the op-walking probe
     * stays cheap when the banner is deep.
     */
    fun parseKmiFromBootData(data: ByteArray, fromPrefixOffset: Int = 0): String? {
        val (kernelOffset, kernelSize) = bootKernelBlock(data) ?: return null
        if (data.size <= kernelOffset + 4) return null

        val kernelEnd = minOf(data.size, kernelOffset + kernelSize)
        if (kernelEnd <= kernelOffset) return null

        // Scan only the new bytes, with overlap for a banner straddling the
        // probe boundary.
        val scanFrom = maxOf(kernelOffset, fromPrefixOffset - KMI_SCAN_OVERLAP)
        if (scanFrom < kernelEnd) {
            parseKmi(data, scanFrom, kernelEnd, kernelOffset)?.let { return it }
        }

        // Compressed kernel: decompress the prefix so far; the banner usually
        // sits early in the output.
        if (isCompressedKernel(data, kernelOffset)) {
            val kernelData = data.copyOfRange(kernelOffset, kernelEnd)
            decompressPartial(kernelData)?.let { parseKmi(it) }?.let { return it }
        }
        return null
    }

    /**
     * Scans arbitrary bytes, e.g. a single op's uncompressed chunk. The page
     * size is unknown here, callers append [pageSizeSuffix].
     */
    fun scanKmi(buffer: ByteArray): String? = parseKmi(buffer, imageOffset = null)

    /**
     * @return (kernel block offset, size), or null without a valid boot header.
     */
    fun bootKernelBlock(data: ByteArray): Pair<Int, Int>? {
        if (data.size < HEADER_READ_SIZE) return null
        if (!startsWith(data, BOOT_MAGIC.toByteArray())) return null
        val kernelSize = data.u32le(8)
        val headerVersion = data.u32le(40)
        if (kernelSize <= 0) return null
        val headerTotal = HEADER_TOTAL_SIZE[headerVersion] ?: return null
        val pageSize = if (headerVersion >= 3) 4096L else data.u32le(36)
        if (pageSize <= 0) return null
        return align(headerTotal, pageSize).toInt() to kernelSize.toInt()
    }

    private fun isCompressedKernel(data: ByteArray, offset: Int): Boolean {
        return startsWithAt(data, offset, gzipMagic) ||
            startsWithAt(data, offset, xzMagic) ||
            startsWithAt(data, offset, lz4FrameMagic) ||
            startsWithAt(data, offset, lz4LegacyMagic)
    }

    private fun readRange(channel: FileChannel, position: Long, length: Long): ByteArray? {
        if (length > Int.MAX_VALUE) return null
        val buffer = ByteBuffer.allocate(length.toInt())
        var total = 0
        while (total < buffer.capacity()) {
            val read = channel.read(buffer, position + total)
            if (read < 0) break
            total += read
        }
        if (total == 0) return null
        buffer.flip()
        val data = ByteArray(total)
        buffer.get(data)
        return data
    }

    /** [imageOffset] is where the kernel image starts in [buffer], or null if unknown. */
    private fun parseKmi(
        buffer: ByteArray,
        from: Int = 0,
        to: Int = buffer.size,
        imageOffset: Int? = 0,
    ): String? {
        val end = minOf(to, buffer.size)
        for (i in maxOf(0, from) until end - 3) {
            val b0 = buffer[i].toInt() and 0xFF
            val b1 = buffer[i + 1].toInt() and 0xFF
            val b2 = buffer[i + 2].toInt() and 0xFF
            val b3 = buffer[i + 3].toInt() and 0xFF
            if (b1 != '.'.code || b2 < '0'.code || b2 > '9'.code) continue
            if (b0 != '5'.code || b3 < '0'.code || b3 > '9'.code) {
                if (b0 < '6'.code || b0 > '9'.code) continue
            }
            val end = minOf(buffer.size, i + 100)
            val nul = (i until end).firstOrNull { buffer[it] == 0.toByte() } ?: end
            val text = String(buffer, i, nul - i, StandardCharsets.UTF_8)
            kmiRegex.find(text)?.let { match ->
                val base = formatKmi(
                    match.groupValues[2],
                    match.groupValues[1],
                    match.groupValues[3].toIntOrNull(),
                )
                return if (imageOffset != null) base + pageSizeSuffix(buffer, imageOffset) else base
            }
        }
        return null
    }

    private fun decompressPartial(data: ByteArray): ByteArray? {
        return try {
            if (!isCompressedKernel(data, 0)) return null
            openKernel(data, 0).use { decompressPrefix(it) }
        } catch (_: Exception) {
            null
        }
    }

    /** Opens the kernel image at [offset], decompressing it if needed. */
    private fun openKernel(data: ByteArray, offset: Int): InputStream {
        val raw = ByteArrayInputStream(data, offset, data.size - offset)
        return when {
            startsWithAt(data, offset, gzipMagic) -> GZIPInputStream(raw)
            startsWithAt(data, offset, xzMagic) -> XZCompressorInputStream(raw)
            startsWithAt(data, offset, lz4FrameMagic) -> FramedLZ4CompressorInputStream(raw)
            startsWithAt(data, offset, lz4LegacyMagic) -> openLegacyLz4(raw)
            else -> raw
        }
    }

    /** Legacy LZ4: a magic, then independent blocks that are prefixed with their size. */
    private fun openLegacyLz4(raw: InputStream): InputStream {
        raw.skip(4)
        val blocks = generateSequence {
            val size = ByteArray(4)
            if (IOUtils.read(raw, size) < size.size) return@generateSequence null
            val block = BoundedInputStream.builder()
                .setInputStream(raw)
                .setMaxCount(size.u32le(0))
                .get()
            BlockLZ4CompressorInputStream(block)
        }.iterator()
        return SequenceInputStream(object : Enumeration<InputStream> {
            override fun hasMoreElements() = blocks.hasNext()
            override fun nextElement() = blocks.next()
        })
    }

    private fun decompressPrefix(input: InputStream): ByteArray? {
        val output = ByteArrayOutputStream()
        val buffer = ByteArray(8192)
        try {
            while (true) {
                val read = input.read(buffer)
                if (read < 0) break
                output.write(buffer, 0, read)
            }
        } catch (_: IOException) {
            // Truncated stream: keep the prefix decompressed so far.
        }
        return if (output.size() > 0) output.toByteArray() else null
    }

    private fun align(value: Long, alignment: Long): Long {
        return (value + alignment - 1) / alignment * alignment
    }

    private fun startsWith(data: ByteArray, magic: ByteArray): Boolean {
        if (data.size < magic.size) return false
        for (i in magic.indices) {
            if (data[i] != magic[i]) return false
        }
        return true
    }

    private fun startsWithAt(data: ByteArray, offset: Int, magic: ByteArray): Boolean {
        if (data.size < offset + magic.size) return false
        for (i in magic.indices) {
            if (data[offset + i] != magic[i]) return false
        }
        return true
    }

    private fun ByteArray.u32le(pos: Int): Long {
        return (this[pos].toLong() and 0xFF) or
            ((this[pos + 1].toLong() and 0xFF) shl 8) or
            ((this[pos + 2].toLong() and 0xFF) shl 16) or
            ((this[pos + 3].toLong() and 0xFF) shl 24)
    }
}
