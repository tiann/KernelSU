package me.weishu.kernelsu.webui.bridge

import android.webkit.JavascriptInterface
import me.weishu.kernelsu.webui.bridge.file.KsuIO
import me.weishu.kernelsu.webui.bridge.pm.KsuPm
import me.weishu.kernelsu.webui.platform.WebUIModuleInfoProvider
import me.weishu.kernelsu.webui.platform.WebUIPackageProvider
import me.weishu.kernelsu.webui.session.WebUIEffect
import me.weishu.kernelsu.webui.session.WebUIStatusBarTheme
import me.weishu.kernelsu.webui.util.Json
import me.weishu.kernelsu.webui.util.JsonElement
import me.weishu.kernelsu.webui.util.ShellCommandBuilder
import me.weishu.kernelsu.webui.util.arrayItems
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
    private val onStatusBarThemeChanged: (WebUIStatusBarTheme) -> Unit,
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
        val execOptions = ShellCommandBuilder.parseExecOptions(options)
        val result = bridgeContext.shellBackend.exec(cmd, execOptions)
        val js = "(function() { try { " + callbackFunc + "(" + result.exitCode + ", " +
                Json.quote(result.stdout) + ", " + Json.quote(result.stderr) +
                "); } catch(e) { console.error(e); } })();"
        evaluateJs(js)
    }

    @JavascriptInterface
    fun spawn(command: String, args: String, options: String?, callbackFunc: String) {
        val argList = Json.parse(args)?.arrayItems()
            ?.mapNotNull { (it as? JsonElement.Str)?.value }
            ?: emptyList()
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
        val js = "(function() { try { " + callbackFunc + "." + name + ".emit('data', " +
                Json.quote(data) + "); } catch(e) { console.error('emitData', e); } })();"
        evaluateJs(js)
    }

    private fun emitExit(callbackFunc: String, code: Int) {
        val js = "(function() { try { " + callbackFunc + ".emit('exit', " + code +
                "); } catch(e) { console.error('emitExit', e); } })();"
        evaluateJs(js)
    }

    private fun emitError(callbackFunc: String, code: Int, stderr: String) {
        val errorObject = JsonElement.Obj(
            listOf(
                "exitCode" to Json.number(code),
                "message" to Json.string(stderr),
            )
        ).toJsonString()
        val js = "(function() { try { var err = " + errorObject + "; " + callbackFunc +
                ".emit('error', err); } catch(e) { console.error('emitErr', e); } })();"
        evaluateJs(js)
    }

    @JavascriptInterface
    fun toast(msg: String) {
        emitEffect(WebUIEffect.ShowToast(msg))
    }

    @JavascriptInterface
    fun fullScreen(enable: Boolean) {
        emitEffect(WebUIEffect.SetFullScreen(enable))
    }

    @JavascriptInterface
    fun enableEdgeToEdge(enable: Boolean) {
        onEdgeToEdgeChanged(enable)
    }

    @JavascriptInterface
    fun setStatusBarTheme(theme: String?) {
        onStatusBarThemeChanged(WebUIStatusBarTheme.parse(theme))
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
}
