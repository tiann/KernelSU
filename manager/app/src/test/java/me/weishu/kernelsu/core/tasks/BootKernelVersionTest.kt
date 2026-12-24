package me.weishu.kernelsu.core.tasks

import org.apache.commons.compress.compressors.lz4.BlockLZ4CompressorOutputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.util.zip.Deflater
import java.util.zip.GZIPOutputStream

class BootKernelVersionTest {
    private fun image(flags: Int): ByteArray {
        val header = ByteArray(64)
        header[24] = flags.toByte()
        "ARMd".toByteArray().copyInto(header, 56)
        return header + "Linux version 6.12.92-android16-6-gabcdef012345 (b@h)\u0000".toByteArray()
    }

    /** Legacy LZ4 with a single literal run, which keeps the banner readable. */
    private fun lz4Legacy(data: ByteArray): ByteArray {
        val block = byteArrayOf(0xF0.toByte(), (data.size - 15).toByte()) + data
        return byteArrayOf(0x02, 0x21, 0x4C, 0x18, block.size.toByte(), 0, 0, 0) + block
    }

    /** Legacy LZ4 with a block per element, compressed so that no banner stays readable. */
    private fun lz4LegacyBlocks(vararg blocks: ByteArray): ByteArray {
        val out = ByteArrayOutputStream()
        out.write(byteArrayOf(0x02, 0x21, 0x4C, 0x18))
        for (data in blocks) {
            val block = ByteArrayOutputStream()
            BlockLZ4CompressorOutputStream(block).use { it.write(data) }
            repeat(4) { out.write(block.size() shr (8 * it)) }
            block.writeTo(out)
        }
        return out.toByteArray()
    }

    /** Level 0 stores the data, which keeps the banner readable. */
    private fun gzip(data: ByteArray, level: Int = Deflater.DEFAULT_COMPRESSION): ByteArray {
        val out = ByteArrayOutputStream()
        object : GZIPOutputStream(out) {
            init {
                def.setLevel(level)
            }
        }.use { it.write(data) }
        return out.toByteArray()
    }

    /** Boot image v4: header page, then the kernel. */
    private fun boot(kernel: ByteArray): ByteArray {
        val header = ByteArray(4096)
        "ANDROID!".toByteArray().copyInto(header)
        repeat(4) { header[8 + it] = (kernel.size shr (8 * it)).toByte() }
        header[40] = 4
        return header + kernel
    }

    @Test
    fun pageSizeSelectsModuleVariant() {
        for ((flags, kmi) in listOf(0b1010 to "android16-6.12", 0b1100 to "android16-6.12-16k")) {
            for (kernel in listOf(
                image(flags),
                lz4Legacy(image(flags)),
                gzip(image(flags)),
                gzip(image(flags), Deflater.NO_COMPRESSION),
            )) {
                assertEquals(kmi, BootKernelVersion.parseKmiFromBootData(boot(kernel)))
                assertEquals(kmi, BootKernelVersion.parseKmiFromBoot(boot(kernel).inputStream()))
            }
        }
    }

    @Test
    fun bannerInLaterLegacyLz4Block() {
        val image = image(0b1100)
        // The repeated text turns the end of the banner's release into a back reference.
        val later = "android16-6-gabcdef012345 ".toByteArray() + image.copyOfRange(64, image.size)
        val kernel = lz4LegacyBlocks(image.copyOf(64) + ByteArray(100_000), later)
        assertFalse(kernel.decodeToString().contains("6.12.92-android16"))
        assertEquals("android16-6.12-16k", BootKernelVersion.parseKmiFromBootData(boot(kernel)))
        assertEquals("android16-6.12-16k", BootKernelVersion.parseKmiFromBoot(boot(kernel).inputStream()))
    }

    @Test
    fun scanKmiDoesNotAppendPageSizeSuffix() {
        val img16k = image(0b1100)
        assertEquals("android16-6.12", BootKernelVersion.scanKmi(img16k))
        assertEquals("-16k", BootKernelVersion.pageSizeSuffix(img16k, 0))
    }
}
