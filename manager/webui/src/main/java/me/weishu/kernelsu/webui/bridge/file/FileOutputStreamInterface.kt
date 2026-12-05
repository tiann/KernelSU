package me.weishu.kernelsu.webui.bridge.file

import android.util.Log
import android.webkit.JavascriptInterface
import java.io.BufferedOutputStream
import java.util.Base64

class FileOutputStreamInterface(private val io: KsuIO) {
    @JavascriptInterface
    fun open(path: String, append: Boolean): String = runCatching {
        if (!io.canOpenStream()) {
            Log.w(TAG, "FileOutputStream open rejected: too many open streams")
            return ""
        }
        val stream = io.openOutputStream(path, append)
        io.registerOutput(BufferedOutputStream(stream, 64 * 1024))
    }.onFailure { Log.e(TAG, "FileOutputStream open failed", it) }.getOrElse { "" }

    @JavascriptInterface
    fun open(path: String): String = open(path, false)

    @JavascriptInterface
    fun writeByte(id: String, b: Int): Boolean = runCatching {
        val stream = io.output(id) ?: return false
        synchronized(stream) { stream.write(b) }
        true
    }.onFailure { Log.e(TAG, "writeByte failed", it) }.getOrElse { false }

    @JavascriptInterface
    fun write(id: String, base64: String): Boolean = runCatching {
        val stream = io.output(id) ?: return false
        val data = Base64.getMimeDecoder().decode(base64)
        synchronized(stream) { stream.write(data) }
        true
    }.onFailure { Log.e(TAG, "write failed", it) }.getOrElse { false }

    @JavascriptInterface
    fun flush(id: String): Boolean = runCatching {
        val stream = io.output(id) ?: return false
        synchronized(stream) { stream.flush() }
        true
    }.onFailure { Log.e(TAG, "flush failed", it) }.getOrElse { false }

    @JavascriptInterface
    fun close(id: String): Boolean {
        val stream = io.removeOutput(id) ?: return false
        return runCatching {
            synchronized(stream) { stream.close() }
            true
        }.onFailure { Log.e(TAG, "close failed", it) }.getOrElse { false }
    }

    fun closeAll() {
        io.pruneOutputs { stream ->
            runCatching { synchronized(stream) { stream.close() } }
                .onFailure { Log.e(TAG, "closeAll failed", it) }
        }
    }
}
