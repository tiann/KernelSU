package me.weishu.kernelsu.webui.bridge

import android.util.Log
import android.webkit.JavascriptInterface
import me.weishu.kernelsu.webui.bridge.file.KsuIO
import me.weishu.kernelsu.webui.bridge.pm.KsuPm
import me.weishu.kernelsu.webui.platform.WebUIModuleInfoProvider
import me.weishu.kernelsu.webui.platform.WebUIPackageProvider
import me.weishu.kernelsu.webui.session.WebUIEffect
import me.weishu.kernelsu.webui.session.WebUISystemBarTheme
import me.weishu.kernelsu.webui.util.ShellCommandBuilder
import org.json.JSONArray
import org.json.JSONObject
import java.io.Closeable

/**
 * The ksu JavaScript bridge. Every signature, JSON field and callback shape matches js/index.js and
 * js/index.d.ts, so pages keep working unchanged.
 *
 * All JavaScript is dispatched through the [WebUIBridgeContext]; nothing uses loadUrl("javascript:").
 */
internal class WebViewInterface(
    private val bridgeContext: WebUIBridgeContext,
    private val moduleInfoProvider: WebUIModuleInfoProvider,
    private val packageProvider: WebUIPackageProvider,
    private val emitEffect: (WebUIEffect) -> Unit,
    private val onEdgeToEdgeChanged: (Boolean) -> Unit,
    private val onSystemBarThemeChanged: (WebUISystemBarTheme) -> Unit,
    private val onFullScreenChanged: (Boolean) -> Unit,
) : Closeable {
    private val ksuIO = KsuIO(bridgeContext.fileSystem)
    private val ksuPm = KsuPm(packageProvider)

    private fun evaluateJs(js: String) {
        bridgeContext.evaluateJavascript(js, null)
    }

    @JavascriptInterface
    fun exec(cmd: String): String = bridgeContext.shellBackend.execSync(cmd)

    @JavascriptInterface
    fun exec(cmd: String, callbackFunc: String) {
        exec(cmd, null, callbackFunc)
    }

    @JavascriptInterface
    fun exec(cmd: String, options: String?, callbackFunc: String) {
        if (!isValidCallbackFunc(callbackFunc)) return
        val execOptions = ShellCommandBuilder.parseExecOptions(options)
        val result = bridgeContext.shellBackend.exec(cmd, execOptions)
        val js = "(function() { try { " + callbackFunc + "(" + result.exitCode + ", " +
                JSONObject.quote(result.stdout) + ", " + JSONObject.quote(result.stderr) +
                "); } catch(e) { console.error(e); } })();"
        evaluateJs(js)
    }

    @JavascriptInterface
    fun spawn(command: String, args: String?, options: String?, callbackFunc: String) {
        if (!isValidCallbackFunc(callbackFunc)) return
        val argList = if (args.isNullOrBlank()) {
            emptyList()
        } else {
            val arr = runCatching { JSONArray(args) }.getOrNull()
            if (arr == null) {
                emptyList()
            } else {
                (0 until arr.length()).mapNotNull { arr.opt(it) as? String }
            }
        }
        val execOptions = ShellCommandBuilder.parseExecOptions(options)
        val handle = bridgeContext.shellBackend.spawn(
            command = command,
            args = argList,
            options = execOptions,
            onStdout = { data -> emitData(callbackFunc, "stdout", data) },
            onStderr = { data -> emitData(callbackFunc, "stderr", data) },
            onExit = { code -> emitExit(callbackFunc, code) },
            onError = { code, stderr -> emitError(callbackFunc, code, stderr) },
        )
        bridgeContext.registerResource(handle)
    }

    private fun emitData(callbackFunc: String, name: String, data: String) {
        if (!isValidCallbackFunc(callbackFunc)) return
        val js = "(function() { try { " + callbackFunc + "." + name + ".emit('data', " +
                JSONObject.quote(data) + "); } catch(e) { console.error('emitData', e); } })();"
        evaluateJs(js)
    }

    private fun emitExit(callbackFunc: String, code: Int) {
        if (!isValidCallbackFunc(callbackFunc)) return
        val js = "(function() { try { " + callbackFunc + ".emit('exit', " + code +
                "); } catch(e) { console.error('emitExit', e); } })();"
        evaluateJs(js)
    }

    private fun emitError(callbackFunc: String, code: Int, stderr: String) {
        if (!isValidCallbackFunc(callbackFunc)) return
        val js = "(function() { try { var err = new Error(); err.exitCode = " + code +
                "; err.message = " + JSONObject.quote(stderr) + "; " + callbackFunc +
                ".emit('error', err); } catch(e) { console.error('emitErr', e); } })();"
        evaluateJs(js)
    }

    private fun isValidCallbackFunc(callbackFunc: String): Boolean {
        if (CALLBACK_FUNC_REGEX.matches(callbackFunc)) return true
        Log.w(TAG, "Rejected invalid callbackFunc: $callbackFunc")
        return false
    }

    @JavascriptInterface
    fun toast(msg: String) {
        emitEffect(WebUIEffect.ShowToast(msg))
    }

    @JavascriptInterface
    fun fullScreen(enable: Boolean) {
        onFullScreenChanged(enable)
    }

    @JavascriptInterface
    fun enableEdgeToEdge(enable: Boolean) {
        onEdgeToEdgeChanged(enable)
    }

    @JavascriptInterface
    fun setSystemBarTheme(theme: String?) {
        onSystemBarThemeChanged(WebUISystemBarTheme.parse(theme))
    }

    @JavascriptInterface
    fun moduleInfo(): String = moduleInfoProvider.getModuleInfoJson(bridgeContext.target, bridgeContext.fileSystem)

    @Deprecated("Use ksu.pm().listPackages() instead")
    @JavascriptInterface
    fun listPackages(type: String): String = KsuPm.buildListPackages(packageProvider, type)

    @Deprecated("Use ksu.pm().getPackagesInfo() instead")
    @JavascriptInterface
    fun getPackagesInfo(packageNamesJson: String): String =
        KsuPm.buildPackagesInfo(packageProvider, packageNamesJson, includeUserId = false)

    @JavascriptInterface
    fun exit() {
        emitEffect(WebUIEffect.Exit)
    }

    @JavascriptInterface
    fun io(): KsuIO = ksuIO

    @JavascriptInterface
    fun pm(): KsuPm = ksuPm

    override fun close() {
        ksuIO.destroy()
    }

    companion object {
        private const val TAG = "WebViewInterface"
        private val CALLBACK_FUNC_REGEX = Regex("""^[A-Za-z_$][A-Za-z0-9_$.]*$""")
    }
}
