package me.weishu.kernelsu.webui.bridge

import me.weishu.kernelsu.webui.config.WebUIModuleTarget
import me.weishu.kernelsu.webui.platform.WebUIFileSystem
import me.weishu.kernelsu.webui.platform.WebUIShellBackend
import java.io.Closeable

/**
 * The host capabilities a [WebUIBridgeFactory] may use while it builds a custom bridge object.
 *
 * Everything here is owned by the hosting [me.weishu.kernelsu.webui.session.WebUISession]. A bridge
 * created from this context runs its [android.webkit.JavascriptInterface] methods on the WebView's
 * JavaBridge background thread, so implementations must not assume the main thread. Any [Closeable]
 * passed to [registerResource], and any [AutoCloseable] bridge instance itself, is closed
 * automatically when the owning session is destroyed.
 */
interface WebUIBridgeContext {
    /** The module whose WebUI is being hosted. */
    val target: WebUIModuleTarget

    /** The window's file system session, usable for reading and writing module files. */
    val fileSystem: WebUIFileSystem

    /** The shell backend the session uses for root commands. */
    val shellBackend: WebUIShellBackend

    /** Evaluates [script] in the page, delivering the result to [callback] when one is supplied. */
    fun evaluateJavascript(script: String, callback: ((String?) -> Unit)? = null)

    /** Registers a [Closeable] that is closed automatically when the session is destroyed. */
    fun registerResource(resource: Closeable)
}

/**
 * Builds the object exposed to JavaScript under a custom bridge name.
 *
 * The factory runs once when the session is created; the returned object is installed with
 * [android.webkit.WebView.addJavascriptInterface].
 */
fun interface WebUIBridgeFactory {
    fun create(context: WebUIBridgeContext): Any
}

/**
 * A host-supplied JavaScript bridge installed next to the built-in `ksu` interface.
 *
 * The [factory] is invoked once per session and its result is added to the WebView under [name].
 * Methods annotated with `@JavascriptInterface` on that object are invoked on the JavaBridge
 * background thread. If the object implements [AutoCloseable], closing it is managed by the session
 * and happens before the file system is torn down. When [bootstrapJs] is set, it is injected from
 * `onPageFinished` so it can install page helpers that call into the bridge.
 */
data class WebUIJavascriptBridge(
    val name: String,
    val bootstrapJs: String? = null,
    val factory: WebUIBridgeFactory,
) {
    init {
        require(name.isNotBlank() && name == name.trim()) {
            "Bridge name must not be blank or have surrounding whitespace: '$name'"
        }
    }

    companion object {
        /**
         * Wraps an already-built [instance] as a bridge, sharing the same bootstrap and validation
         * rules as [WebUIJavascriptBridge].
         */
        fun of(name: String, instance: Any, bootstrapJs: String? = null): WebUIJavascriptBridge =
            WebUIJavascriptBridge(
                name = name,
                bootstrapJs = bootstrapJs,
                factory = { instance },
            )
    }
}

/**
 * Rejects custom bridges whose names clash with a [reservedNames] built-in interface or with each
 * other. Intended to run before a session spins up its root shell.
 */
internal fun validateCustomBridges(bridges: List<WebUIJavascriptBridge>, reservedNames: Set<String>) {
    val seen = HashSet<String>()
    for ((name) in bridges) {
        require(name !in reservedNames) {
            "Bridge name '$name' conflicts with a reserved built-in interface"
        }
        require(seen.add(name)) {
            "Duplicate custom bridge name: '$name'"
        }
    }
}

/** Returns the non-blank bootstrap scripts in bridge order, dropping the missing and empty ones. */
internal fun extractBootstrapScripts(bridges: List<WebUIJavascriptBridge>): List<String> =
    bridges.mapNotNull { bridge -> bridge.bootstrapJs?.takeIf(String::isNotBlank) }
