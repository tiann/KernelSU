package me.weishu.kernelsu.webui.session

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.View
import android.view.ViewGroup
import android.webkit.JsPromptResult
import android.webkit.JsResult
import android.webkit.RenderProcessGoneDetail
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.annotation.MainThread
import androidx.webkit.ScriptHandler
import androidx.webkit.WebViewAssetLoader
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.getAndUpdate
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import me.weishu.kernelsu.webui.asset.BlobDownloadHandler
import me.weishu.kernelsu.webui.asset.WebRootPathHandler
import me.weishu.kernelsu.webui.bridge.WebUIBridgeContext
import me.weishu.kernelsu.webui.bridge.WebUIDownloadInterface
import me.weishu.kernelsu.webui.bridge.WebUIJavascriptBridge
import me.weishu.kernelsu.webui.bridge.WebViewInterface
import me.weishu.kernelsu.webui.bridge.extractBootstrapScripts
import me.weishu.kernelsu.webui.bridge.validateCustomBridges
import me.weishu.kernelsu.webui.config.WebUIInsets
import me.weishu.kernelsu.webui.config.WebUIModuleTarget
import me.weishu.kernelsu.webui.config.WebUISessionConfig
import me.weishu.kernelsu.webui.config.buildStyleInjectorJs
import me.weishu.kernelsu.webui.platform.WebUIFileSystem
import me.weishu.kernelsu.webui.platform.WebUIPackageInfo
import me.weishu.kernelsu.webui.platform.WebUIPackageProvider
import me.weishu.kernelsu.webui.platform.WebUIPlatform
import me.weishu.kernelsu.webui.platform.WebUIShellBackend
import me.weishu.kernelsu.webui.policy.NavigationDecision
import me.weishu.kernelsu.webui.util.WebUIFileChooserHelper
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.Closeable
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

/**
 * One hosted WebUI window: the WebView, its bridges, its file system session and its reactive state.
 *
 * The session exposes [state] and [effects] so a host (Compose, View, plain Activity) can render the
 * page and react to toasts, dialogs and navigation without the runtime depending on any UI toolkit.
 */
class WebUISession private constructor(
    private val context: Context,
    private val target: WebUIModuleTarget,
    private val platform: WebUIPlatform,
    private val config: WebUISessionConfig,
    private val fileSystem: WebUIFileSystem,
    private val registry: SessionResourceRegistry = SessionResourceRegistry().apply {
        registerFinalizer(
            fileSystem
        )
    },
) {
    private val mainHandler = Handler(Looper.getMainLooper())
    private val disposeScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val blobDownloadHandler = BlobDownloadHandler()
    private val colorsCss = AtomicReference(config.initialColorsCss)
    private val currentInsets = AtomicReference(config.initialInsets)

    @Volatile
    private var insetsActive = false

    @Volatile
    private var colorsCssRequested = false

    private val destroyed = AtomicBoolean(false)

    @Volatile
    private var viewGone = false

    private val loadLock = Any()

    /** Set once a home-page load has been scheduled, so [loadHomePage] never loads twice. */
    @Volatile
    private var isUrlLoaded = false

    private val _state = MutableStateFlow(WebUISessionState())
    val state: StateFlow<WebUISessionState> = _state.asStateFlow()

    private val effectChannel = Channel<WebUIEffect>(Channel.BUFFERED)
    val effects: Flow<WebUIEffect> = effectChannel.receiveAsFlow()

    private val fileChooserRequestId = AtomicLong(0L)
    private val fileChooserLock = Any()
    private var pendingFileCallback: ValueCallback<Array<Uri>>? = null
    private var layoutChangeListener: View.OnLayoutChangeListener? = null
    private val dialogId = AtomicLong(0L)

    private val downloadJs: String by lazy {
        val raw = runCatching {
            context.assets.open("webview/download.js").bufferedReader(Charsets.UTF_8)
                .use { it.readText() }
        }.getOrDefault("")
        if (config.domain != WebUISessionConfig.DEFAULT_DOMAIN) {
            raw.replace("'${WebUISessionConfig.DEFAULT_DOMAIN}'", JSONObject.quote(config.domain))
        } else {
            raw
        }
    }

    private val assetLoader: WebViewAssetLoader = createAssetLoader()

    val webView: WebView = createWebView()

    private var retainBridgeScriptHandler: ScriptHandler? = null

    private val bridgeContext: WebUIBridgeContext = SessionBridgeContext()

    /**
     * The built-in bridges always include `ksu`; `ksu_download` is added only when downloads are
     * enabled, so its lazy bootstrap script is never read when downloads are disabled.
     */
    private val builtInBridges: List<WebUIJavascriptBridge> = buildList {
        add(
            WebUIJavascriptBridge(KSU_JS_INTERFACE_NAME) { ctx ->
                WebViewInterface(
                    bridgeContext = ctx,
                    moduleInfoProvider = platform.moduleInfoProvider,
                    packageProvider = if (config.enablePackageManager) platform.packageProvider else EmptyPackageProvider,
                    emitEffect = ::emit,
                    onEdgeToEdgeChanged = ::onEdgeToEdgeRequested,
                    onSystemBarThemeChanged = { theme -> _state.update { it.copy(systemBarTheme = theme) } },
                    onFullScreenChanged = { enable -> _state.update { it.copy(isFullScreen = enable) } },
                )
            },
        )
        if (config.enableDownloads) {
            add(
                WebUIJavascriptBridge(
                    KSU_DOWNLOAD_JS_INTERFACE_NAME,
                    bootstrapJs = downloadJs
                ) { _ ->
                    val download = WebUIDownloadInterface(
                        downloadSink = platform.downloadSink,
                        blobs = blobDownloadHandler,
                        cacheDirProvider = { context.cacheDir },
                        emitEffect = ::emit,
                    )
                    webView.setDownloadListener { url, _, _, _, _ ->
                        val host = runCatching { Uri.parse(url).host }.getOrNull()
                        if (!host.equals(
                                BlobDownloadHandler.BLOB_DOWNLOAD_HOST,
                                ignoreCase = true
                            )
                        ) {
                            download.openExternal(url)
                        }
                    }
                    download
                },
            )
        }
    }

    private val allBridges: List<WebUIJavascriptBridge> = builtInBridges + config.extraBridges

    /** Bootstrap scripts from every bridge (built-in first, then custom), injected on page finish. */
    private val bootstrapScripts: List<String> = extractBootstrapScripts(allBridges)

    init {
        // Defensive re-check: create() already validated, but the constructor must never install an
        // illegal set of bridges even if it is reached directly.
        validateCustomBridges(config.extraBridges, reservedBridgeNames(config.enableDownloads))
        // fileSystem is registered as a finalizer on registry, so any AutoCloseable bridge or
        // runtime resource closes before fileSystem is torn down — both on normal destroy() and
        // on rollback when construction fails mid-way.
        try {
            installWebViewClients()
            allBridges.forEach { bridge ->
                val instance = bridge.factory.create(bridgeContext)
                if (instance is AutoCloseable) {
                    registerResource { instance.close() }
                }
                installBridge(instance, bridge.name)
            }
            installDocumentStartScripts()
        } catch (throwable: Throwable) {
            destroyed.set(true)
            viewGone = true
            detachAndDestroyWebView()
            registry.disposeAllAsync(disposeScope)
            throw throwable
        }
    }

    private fun registerResource(resource: Closeable) {
        if (!registry.register(resource)) {
            runCatching { resource.close() }
                .onFailure { Log.w(TAG, "Failed to close late-registered session resource", it) }
        }
    }

    private fun installDocumentStartScripts() {
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) return
        try {
            retainBridgeScriptHandler = WebViewCompat.addDocumentStartJavaScript(
                webView,
                RETAIN_BRIDGE_WRAPPERS,
                setOf("https://${config.domain}"),
            )
        } catch (error: RuntimeException) {
            Log.w(TAG, "Could not install document-start bridge retention script", error)
        }
    }

    /**
     * Installs a host-supplied custom bridge. The concrete object is provided at runtime, so lint
     * cannot see its @JavascriptInterface methods; the requirement is on the host implementation.
     */
    @SuppressLint("JavascriptInterface")
    private fun installBridge(instance: Any, name: String) {
        webView.addJavascriptInterface(instance, name)
    }

    /**
     * Exposes the session's capabilities to a [me.weishu.kernelsu.webui.bridge.WebUIJavascriptBridge]
     * factory. JavaScript dispatch is posted to the main thread and dropped once the session or its
     * view is gone; resources registered through it are owned by the session's [registry].
     */
    private inner class SessionBridgeContext : WebUIBridgeContext {
        override val target: WebUIModuleTarget get() = this@WebUISession.target

        override val fileSystem: WebUIFileSystem get() = this@WebUISession.fileSystem

        override val shellBackend: WebUIShellBackend get() = this@WebUISession.platform.shellBackend

        override fun evaluateJavascript(script: String, callback: ((String?) -> Unit)?) {
            if (destroyed.get() || viewGone) return
            val valueCallback: ValueCallback<String>? =
                callback?.let { cb -> ValueCallback { cb(it) } }
            mainHandler.post {
                if (!destroyed.get() && !viewGone) webView.evaluateJavascript(
                    script,
                    valueCallback
                )
            }
        }

        override fun registerResource(resource: Closeable) =
            this@WebUISession.registerResource(resource)
    }

    private fun createAssetLoader(): WebViewAssetLoader {
        val handler = WebRootPathHandler(
            fileSystem = fileSystem,
            webRoot = target.webRoot,
            insetsProvider = { currentInsets.get() },
            onInsetsRequested = { enable -> if (enable) onEdgeToEdgeRequested(true) },
            onColorsRequested = {
                colorsCssRequested = true
                syncColorsToView()
            },
        )
        return WebViewAssetLoader.Builder()
            .setDomain(config.domain)
            .addPathHandler("/", handler)
            .build()
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun createWebView(): WebView {
        val view = WebView(context)
        if (config.transparentBackground) {
            view.setBackgroundColor(Color.TRANSPARENT)
        }
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
        }
        return view
    }

    @SuppressLint("MissingOnRenderProcessGone")
    private fun installWebViewClients() {
        webView.webViewClient = object : WebViewClient() {
            override fun onPageCommitVisible(view: WebView?, url: String?) {
                if (destroyed.get() || viewGone) return
                reinjectOnNavigation()
                _state.update { it.copy(loadState = LoadState.Ready) }
                super.onPageCommitVisible(view, url)
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                if (destroyed.get() || viewGone) return
                // Safety net: some WebView versions never call onPageCommitVisible, so a committed
                // page that is still Initializing/LoadingPage is promoted to Ready here too.
                _state.update { state ->
                    if (state.loadState == LoadState.LoadingPage || state.loadState == LoadState.Initializing) {
                        state.copy(loadState = LoadState.Ready)
                    } else {
                        state
                    }
                }
                bootstrapScripts.forEach { script -> view?.evaluateJavascript(script, null) }
                reinjectOnNavigation()
                super.onPageFinished(view, url)
            }

            override fun onRenderProcessGone(
                view: WebView?,
                detail: RenderProcessGoneDetail?
            ): Boolean {
                handleRenderProcessGone()
                return true
            }

            override fun shouldOverrideUrlLoading(
                view: WebView?,
                request: WebResourceRequest?
            ): Boolean {
                val url = request?.url ?: return false
                return handleTopLevelNavigation(url)
            }

            override fun shouldInterceptRequest(
                view: WebView,
                request: WebResourceRequest
            ): WebResourceResponse? =
                interceptRequest(view, request)

            override fun doUpdateVisitedHistory(view: WebView?, url: String?, isReload: Boolean) {
                if (destroyed.get() || viewGone) return
                _state.update { it.copy(canGoBack = view?.canGoBack() ?: false) }
                if (config.enableDownloads && downloadJs.isNotBlank()) {
                    view?.evaluateJavascript(downloadJs, null)
                }
                reinjectOnNavigation()
                super.doUpdateVisitedHistory(view, url, isReload)
            }
        }
        webView.webChromeClient = object : WebChromeClient() {
            override fun onJsAlert(
                view: WebView?,
                url: String?,
                message: String?,
                result: JsResult?
            ): Boolean {
                if (message == null || result == null) return false
                val id = dialogId.incrementAndGet()
                showDialog(
                    WebUIDialogRequest.Alert(id, message) {
                        clearDialog(id)
                        result.confirm()
                    }
                )
                return true
            }

            override fun onJsConfirm(
                view: WebView?,
                url: String?,
                message: String?,
                result: JsResult?
            ): Boolean {
                if (message == null || result == null) return false
                val id = dialogId.incrementAndGet()
                showDialog(
                    WebUIDialogRequest.Confirm(id, message) { confirmed ->
                        clearDialog(id)
                        if (confirmed) result.confirm() else result.cancel()
                    }
                )
                return true
            }

            override fun onJsPrompt(
                view: WebView?,
                url: String?,
                message: String?,
                defaultValue: String?,
                result: JsPromptResult?,
            ): Boolean {
                if (message == null || result == null) return false
                val id = dialogId.incrementAndGet()
                showDialog(
                    WebUIDialogRequest.Prompt(
                        id = id,
                        message = message,
                        defaultValue = defaultValue ?: "",
                        onConfirm = { text ->
                            clearDialog(id)
                            result.confirm(text)
                        },
                        onCancel = {
                            clearDialog(id)
                            result.cancel()
                        },
                    )
                )
                return true
            }

            override fun onShowFileChooser(
                webView: WebView?,
                filePathCallback: ValueCallback<Array<Uri>>?,
                fileChooserParams: FileChooserParams?,
            ): Boolean {
                if (filePathCallback == null) return false
                if (destroyed.get() || viewGone) {
                    filePathCallback.onReceiveValue(null)
                    return true
                }
                val intent = WebUIFileChooserHelper.createChooserIntent(fileChooserParams)
                val requestId = beginFileChooser(filePathCallback)
                if (requestId == null) {
                    filePathCallback.onReceiveValue(null)
                    return true
                }
                emit(WebUIEffect.RequestFileChooser(requestId, intent))
                return true
            }
        }
    }

    private fun handleRenderProcessGone() {
        viewGone = true
        cleanupViewState()
        detachAndDestroyWebView()
        _state.update { it.copy(loadState = LoadState.Crashed, activeDialog = null) }
        emit(WebUIEffect.RenderProcessCrashed)
    }

    private fun cleanupViewState() {
        synchronized(fileChooserLock) {
            pendingFileCallback?.onReceiveValue(null)
            pendingFileCallback = null
        }
        dismissActiveDialog()
        layoutChangeListener?.let { listener ->
            runWebViewCleanup("removeOnLayoutChangeListener") {
                webView.removeOnLayoutChangeListener(listener)
            }
        }
        layoutChangeListener = null
    }

    private fun detachAndDestroyWebView() {
        runWebViewCleanup("stopLoading") { webView.stopLoading() }
        runWebViewCleanup("removeView") { (webView.parent as? ViewGroup)?.removeView(webView) }
        runWebViewCleanup("removeDocumentStartScript") {
            retainBridgeScriptHandler?.remove()
            retainBridgeScriptHandler = null
        }
        runWebViewCleanup("destroy") { webView.destroy() }
    }

    private inline fun runWebViewCleanup(action: String, block: () -> Unit) {
        try {
            block()
        } catch (error: RuntimeException) {
            Log.w(TAG, "WebView cleanup failed during $action", error)
        }
    }

    private fun handleTopLevelNavigation(url: Uri): Boolean {
        if (url.toString() == "about:blank") return false
        val scheme = url.scheme
        val host = url.host
        if (scheme.equals("https", ignoreCase = true) && host.equals(
                config.domain,
                ignoreCase = true
            )
        ) return false
        if (config.enableDownloads && blobDownloadHandler.matchesBlobHost(
                scheme,
                host
            )
        ) return false
        val decision = platform.navigationPolicy.onTopLevelNavigation(url, config.domain)
        return when (decision) {
            NavigationDecision.AllowInWebView -> false
            NavigationDecision.OpenExternally -> {
                emit(WebUIEffect.OpenExternalUrl(url.toString()))
                true
            }

            NavigationDecision.Block -> true
        }
    }

    private fun interceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
        val url = request.url
        for (interceptor in config.extraInterceptors) {
            interceptor.intercept(view, request)?.let { return it }
        }
        if (config.enableDownloads) {
            blobDownloadHandler.shouldInterceptRequest(request)?.let { return it }
        }
        if (config.enableAppIcons && url.scheme.equals("ksu", ignoreCase = true) &&
            url.host.equals("icon", ignoreCase = true)
        ) {
            return handleIconRequest(url)
        }
        if (!platform.navigationPolicy.allowSubresourceRequest(url, config.domain)) {
            return blockedResponse()
        }
        return assetLoader.shouldInterceptRequest(url)
    }

    private fun handleIconRequest(url: Uri): WebResourceResponse {
        val packageName = url.path?.removePrefix("/")?.takeIf { it.isNotEmpty() }
            ?: return notFoundResponse()
        val bitmap = platform.packageProvider.loadAppIcon(packageName, config.iconSizePx)
            ?: return notFoundResponse()
        val output = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.PNG, 100, output)
        return WebResourceResponse(
            "image/png", null, 200, "OK", CORS_HEADERS, ByteArrayInputStream(output.toByteArray())
        )
    }

    private fun notFoundResponse(): WebResourceResponse = WebResourceResponse(
        "text/plain", "utf-8", 404, "Not Found", CORS_HEADERS,
        ByteArrayInputStream("No such package".toByteArray()),
    )

    private fun blockedResponse(): WebResourceResponse = WebResourceResponse(
        "text/plain",
        "utf-8",
        403,
        "Forbidden",
        CORS_HEADERS,
        ByteArrayInputStream("Blocked".toByteArray())
    )

    private fun reinjectOnNavigation() {
        if (insetsActive) {
            val insets = currentInsets.get()
            if (insets is WebUIInsets.Custom) injectInsets(insets)
        }
        if (colorsCssRequested) {
            syncColorsToView()
        }
    }

    private fun onEdgeToEdgeRequested(enable: Boolean) {
        insetsActive = enable
        _state.update { it.copy(isEdgeToEdge = enable) }
        if (enable) {
            val insets = currentInsets.get()
            if (insets is WebUIInsets.Custom) injectInsets(insets)
        }
    }

    private fun showDialog(request: WebUIDialogRequest) {
        if (destroyed.get() || viewGone) {
            request.cancel()
            return
        }
        val previous = _state.getAndUpdate { it.copy(activeDialog = request) }.activeDialog
        if (previous != null && previous.id != request.id) {
            previous.cancel()
        }
    }

    private fun clearDialog(id: Long) {
        _state.update { if (it.activeDialog?.id == id) it.copy(activeDialog = null) else it }
    }

    private fun emit(effect: WebUIEffect) {
        effectChannel.trySend(effect)
    }

    private fun beginFileChooser(callback: ValueCallback<Array<Uri>>): Long? =
        synchronized(fileChooserLock) {
            if (pendingFileCallback != null) {
                null
            } else {
                pendingFileCallback = callback
                fileChooserRequestId.incrementAndGet()
            }
        }

    /** Updates the live colors stylesheet; applies or clears it immediately when active. */
    fun updateColorsCss(css: String) {
        if (colorsCss.getAndSet(css) == css) return
        if (!colorsCssRequested && css.isNotEmpty()) return
        syncColorsToView()
    }

    private fun syncColorsToView() {
        if (destroyed.get() || viewGone) return
        val apply = Runnable {
            if (!destroyed.get() && !viewGone) {
                val css = colorsCss.get()
                if (colorsCssRequested || css.isEmpty()) {
                    webView.evaluateJavascript(buildStyleInjectorJs(COLORS_STYLE_ID, css), null)
                }
            }
        }
        if (Looper.myLooper() == Looper.getMainLooper()) {
            apply.run()
        } else {
            mainHandler.post(apply)
        }
    }

    /** Stores the host-provided insets and, when edge-to-edge is active, pushes them into the page. */
    fun updateInsets(insets: WebUIInsets) {
        if (currentInsets.getAndSet(insets) == insets) return
        if (!insetsActive) return
        injectInsets(insets)
    }

    private fun injectInsets(insets: WebUIInsets) {
        if (destroyed.get() || viewGone) return
        val js = insets.js
        mainHandler.post { if (!destroyed.get() && !viewGone) webView.evaluateJavascript(js, null) }
    }

    fun loadHomePage(waitForLayout: Boolean = true) {
        if (destroyed.get() || viewGone) return
        synchronized(loadLock) {
            if (isUrlLoaded) return
            isUrlLoaded = true
        }
        _state.update { if (it.loadState == LoadState.Initializing) it.copy(loadState = LoadState.LoadingPage) else it }
        mainHandler.post {
            if (destroyed.get() || viewGone) return@post
            if (!waitForLayout || (webView.width > 0 && webView.height > 0)) {
                webView.loadUrl(config.homePageUrl)
                return@post
            }
            val listener = object : View.OnLayoutChangeListener {
                override fun onLayoutChange(
                    v: View,
                    left: Int,
                    top: Int,
                    right: Int,
                    bottom: Int,
                    oldLeft: Int,
                    oldTop: Int,
                    oldRight: Int,
                    oldBottom: Int,
                ) {
                    if (v.width > 0 && v.height > 0) {
                        v.removeOnLayoutChangeListener(this)
                        layoutChangeListener = null
                        if (!destroyed.get() && !viewGone) webView.loadUrl(config.homePageUrl)
                    }
                }
            }
            layoutChangeListener = listener
            webView.addOnLayoutChangeListener(listener)
        }
    }

    fun onResume() {
        mainHandler.post { if (!destroyed.get() && !viewGone) webView.onResume() }
    }

    fun onPause() {
        mainHandler.post { if (!destroyed.get() && !viewGone) webView.onPause() }
    }

    @MainThread
    fun goBack(): Boolean {
        check(Looper.myLooper() == Looper.getMainLooper()) { "goBack() must be called on the main thread" }
        if (destroyed.get() || viewGone) return false
        val canGoBack = webView.canGoBack()
        if (canGoBack) webView.goBack()
        return canGoBack
    }

    fun setTextZoom(textZoom: Int) {
        mainHandler.post { if (!destroyed.get() && !viewGone) webView.settings.textZoom = textZoom }
    }

    fun submitFileChooserResult(requestId: Long, uris: Array<Uri>?) {
        synchronized(fileChooserLock) {
            if (requestId == fileChooserRequestId.get() && pendingFileCallback != null) {
                pendingFileCallback?.onReceiveValue(uris)
                pendingFileCallback = null
            }
        }
    }

    fun dismissActiveDialog() {
        _state.value.activeDialog?.cancel()
    }

    /** Idempotent teardown: cancels pending work and closes the file system and spawn shells. */
    fun destroy() {
        if (!destroyed.compareAndSet(false, true)) return
        if (Looper.myLooper() == Looper.getMainLooper()) {
            teardownView()
        } else {
            mainHandler.post { teardownView() }
        }
        registry.disposeAllAsync(disposeScope)
    }

    private fun teardownView() {
        cleanupViewState()
        _state.update { it.copy(activeDialog = null) }
        if (!viewGone) {
            viewGone = true
            detachAndDestroyWebView()
        }
    }

    companion object {
        private const val TAG = "WebUISession"
        private const val KSU_JS_INTERFACE_NAME = "ksu"
        private const val KSU_DOWNLOAD_JS_INTERFACE_NAME = "ksu_download"
        private const val COLORS_STYLE_ID = "__ksu_colors__"
        private val CORS_HEADERS = mapOf("Access-Control-Allow-Origin" to "*")

        // Workaround: https://chromium-review.googlesource.com/c/chromium/src/+/9053421
        private const val RETAIN_BRIDGE_WRAPPERS = """
            (() => {
                const ksu = window.ksu;
                if (!ksu) return;
                const io = ksu.io();
                Object.defineProperty(window, Symbol(), {
                    value: [io, ksu.pm(), io?.FileInputStream(), io?.FileOutputStream(), io?.RandomAccessFile()]
                });
            })();
        """

        /** Interface names a custom bridge must not collide with, given the download toggle. */
        internal fun reservedBridgeNames(enableDownloads: Boolean): Set<String> =
            if (enableDownloads) {
                setOf(KSU_JS_INTERFACE_NAME, KSU_DOWNLOAD_JS_INTERFACE_NAME)
            } else {
                setOf(KSU_JS_INTERFACE_NAME)
            }

        /** Used when the host disables the package manager, so ksu.pm() and legacy calls stay empty. */
        private val EmptyPackageProvider = object : WebUIPackageProvider {
            override fun listPackages(): List<WebUIPackageInfo> = emptyList()
            override fun loadAppIcon(packageName: String, sizePx: Int): Bitmap? = null
        }

        /**
         * Opens a file system session and detects the WebView version off the main thread, then
         * builds the window on the main thread. If detection or construction fails or is cancelled,
         * the file system is closed before the failure propagates.
         */
        suspend fun create(
            context: Context,
            target: WebUIModuleTarget,
            platform: WebUIPlatform = WebUIPlatform.default(context),
            config: WebUISessionConfig = WebUISessionConfig(),
        ): WebUISession {
            // Fail fast on an illegal configuration before spending a root shell on a session.
            validateCustomBridges(config.extraBridges, reservedBridgeNames(config.enableDownloads))
            val parentContext = currentCoroutineContext()
            val fileSystem =
                withContext(Dispatchers.IO) { platform.fileSystemFactory.openSession() }
            if (!parentContext.isActive) {
                withContext(Dispatchers.IO + NonCancellable) { runCatching { fileSystem.close() } }
                throw CancellationException()
            }
            val registry = SessionResourceRegistry().apply { registerFinalizer(fileSystem) }
            try {
                return withContext(Dispatchers.Main + NonCancellable) {
                    val session =
                        WebUISession(context, target, platform, config, fileSystem, registry)
                    if (!parentContext.isActive) {
                        session.destroy()
                        throw CancellationException()
                    }
                    session
                }
            } catch (throwable: Throwable) {
                withContext(Dispatchers.IO + NonCancellable) {
                    registry.disposeAllAsync(this).join()
                }
                throw throwable
            }
        }

        fun setWebContentsDebuggingEnabled(enabled: Boolean) {
            WebView.setWebContentsDebuggingEnabled(enabled)
        }
    }
}
