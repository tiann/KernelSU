package me.weishu.kernelsu.core.tasks

import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.ByteArrayOutputStream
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

    private fun gzip(data: ByteArray): ByteArray {
        val out = ByteArrayOutputStream()
        GZIPOutputStream(out).use { it.write(data) }
        return out.toByteArray()
    }

    /** Boot image v4: header page, then the kernel. */
    private fun boot(kernel: ByteArray): ByteArray {
        val header = ByteArray(4096)
        "ANDROID!".toByteArray().copyInto(header)
        header[8] = kernel.size.toByte()
        header[40] = 4
        return header + kernel
    }

    @Test
    fun pageSizeSelectsModuleVariant() {
        for ((flags, kmi) in listOf(0b1010 to "android16-6.12", 0b1100 to "android16-6.12-16k")) {
            for (kernel in listOf(image(flags), lz4Legacy(image(flags)), gzip(image(flags)))) {
                assertEquals(kmi, BootKernelVersion.parseKmiFromBootData(boot(kernel)))
                assertEquals(kmi, BootKernelVersion.parseKmiFromBoot(boot(kernel).inputStream()))
            }
        }
    }

    @Test
    fun scanKmiDoesNotAppendPageSizeSuffix() {
        val img16k = image(0b1100)
        assertEquals("android16-6.12", BootKernelVersion.scanKmi(img16k))
        assertEquals("-16k", BootKernelVersion.pageSizeSuffix(img16k, 0))
    }
}
