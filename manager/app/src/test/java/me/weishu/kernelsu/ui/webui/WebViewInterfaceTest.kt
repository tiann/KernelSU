package me.weishu.kernelsu.ui.webui

import me.weishu.kernelsu.ui.webui.file.KsuIO
import me.weishu.kernelsu.ui.webui.file.ManagedInputStream
import me.weishu.kernelsu.ui.webui.pm.KsuPm
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Test
import java.io.ByteArrayInputStream

class WebViewInterfaceTest {
    @Test
    fun bridgeAccessorsReturnTheSameSingletons() {
        val bridge = WebViewInterface(WebUIState())
        val io = bridge.io()
        assertSame(KsuIO, io)
        assertSame(KsuPm, bridge.pm())
        assertSame(io, bridge.io())
        assertSame(bridge.pm(), bridge.pm())
        assertSame(io.FileInputStream(), bridge.io().FileInputStream())
        assertSame(io.FileOutputStream(), bridge.io().FileOutputStream())
        assertSame(io.RandomAccessFile(), bridge.io().RandomAccessFile())
        assertNotSame(io.File("file"), io.File("file"))
    }

    @Test
    fun destroyingTheBridgeClosesStreamsOnlyOnce() {
        val bridge = WebViewInterface(WebUIState())
        val stream =
            object : ByteArrayInputStream(byteArrayOf()) {
                var closes = 0

                override fun close() {
                    closes++
                    super.close()
                }
            }
        val io = bridge.io()
        io.openInputStreams["test"] = ManagedInputStream(stream)
        bridge.destroy()
        bridge.destroy()
        assertFalse(io.openInputStreams.containsKey("test"))
        assertEquals(1, stream.closes)
    }
}
