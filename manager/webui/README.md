# KernelSU WebUI (`:webui`)

Reusable Android library module providing the KernelSU WebUI runtime backed by `libsu`, without coupling to Jetpack Compose, Material 3, Miuix, or KernelSU Manager internals.

## What Is Included

- **Two-tier lifecycle (`WebUIPlatform` + `WebUISession`)**: process-wide `WebUIPlatform` for shared shell, root filesystem, module metadata, package, download, and navigation policies; window-scoped `WebUISession` owning the `WebView`, reactive `state: StateFlow<WebUISessionState>`, one-shot `effects: Flow<WebUIEffect>`, and automatic resource teardown.
- **Core `window.ksu` JS bridge (`WebViewInterface`)**: `exec`, `spawn`, `toast`, `fullScreen`, `enableEdgeToEdge`, `setSystemBarTheme`, `moduleInfo`, `exit`, `io()`, `pm()`, and deprecated `listPackages` / `getPackagesInfo`.
- **Root File I/O (`me.weishu.kernelsu.webui.bridge.file.KsuIO`)**: per-session `File`, `FileInputStream`, `FileOutputStream`, and `RandomAccessFile` bridges backed by `libsu-io`.
- **Package Manager bridge (`me.weishu.kernelsu.webui.bridge.pm.KsuPm`)** and `ksu://icon/<packageName>` app icon interception.
- **Root asset serving (`WebRootPathHandler` + `MimeUtil`)**: serves `<modDir>/webroot` via `WebViewAssetLoader` with path-traversal protection and virtual `/internal/insets.css` and `/internal/colors.css` endpoints (with live JS style injection).
- **Download bridge (`WebUIDownloadInterface` + `BlobDownloadHandler` + `assets/webview/download.js`)**: saves base64 downloads via `WebUIDownloadSink` (`MediaStoreDownloadSink` by default), spools large chunked blob downloads, and forwards external links.
- **Extensibility**: pluggable `WebUIJavascriptBridge` (`extraBridges`) and `WebUIRequestInterceptor` (`extraInterceptors`) via `WebUISessionConfig`.
- **Helpers**: `WebUILauncher`, `WebUIInsets` (`NativeEnv` / `Custom`), `WebUIColors.toCssVars`, `WebUISystemBars` (`hideSystemUI` / `showSystemUI` / `setFullScreen`), `WebUIFileChooserHelper`, and `WebViewVersionUtil`.

## What Stays in the Host App

- Activity / Fragment / Compose screen hosting `session.webView`, loading indicator, and back navigation (`session.goBack()`).
- Rendering JS dialog requests (`session.state.value.activeDialog`: `Alert`, `Confirm`, `Prompt`) and launching file choosers for `WebUIEffect.RequestFileChooser`.
- Extracting theme / Monet colors (Material 3, Miuix, XML resources, etc.) and applying system bar icon theme (`state.systemBarTheme`) or fullscreen (`state.isFullScreen`).
- Download notifications, toasts (`WebUIEffect.ShowToast`), and external URL handling (`WebUIEffect.OpenExternalUrl`).

## Quick Start

Add the `:webui` module dependency:

```kotlin
dependencies {
    implementation(projects.webui)
}
```

### Minimal Usage

```kotlin
// Inside a coroutine (e.g. lifecycleScope.launch or LaunchedEffect):
val session = WebUISession.create(
    context = activity,
    target = WebUIModuleTarget(id = moduleId),
)

// Observe state (loadState, canGoBack, isEdgeToEdge, isFullScreen, systemBarTheme, activeDialog)
// and one-shot effects:
lifecycleScope.launch {
    session.effects.collect { effect ->
        when (effect) {
            is WebUIEffect.ShowToast -> Toast.makeText(activity, effect.message, Toast.LENGTH_SHORT).show()
            is WebUIEffect.RequestFileChooser -> {
                pendingFileRequestId = effect.requestId
                fileLauncher.launch(effect.intent)
            }
            is WebUIEffect.OpenExternalUrl -> openBrowser(effect.url)
            WebUIEffect.RenderProcessCrashed,
            WebUIEffect.Exit -> activity.finish()
        }
    }
}

// Apply state.isFullScreen, e.g.:
// WebUISystemBars.setFullScreen(activity.window, state.isFullScreen)

// Attach session.webView to your ViewGroup or Compose AndroidView, then:
session.loadHomePage()

// Forward lifecycle events:
// session.onResume()
// session.onPause()
// session.destroy()
```

### Customizing Platform & Session

Create a shared `WebUIPlatform` once (e.g. in your `Application` or singleton) and pass per-window options in `WebUISessionConfig`:

```kotlin
val platform = WebUIPlatform.Builder(appContext)
    .setShellBackend(LibsuShellBackend(::createRootShell))
    .setModuleInfoProvider { target, _ -> buildModuleInfoJson(target.id) }
    .setPackageProvider(MyPackageProvider(appContext))
    .setDownloadSink(MyDownloadSink(appContext)) // or subclass MediaStoreDownloadSink
    .setNavigationPolicy(WebUINavigationPolicy.Default)
    .build()

val session = WebUISession.create(
    context = activity,
    target = WebUIModuleTarget(id = moduleId),
    platform = platform,
    config = WebUISessionConfig(
        initialInsets = WebUIInsets.NativeEnv, // or WebUIInsets.Custom(...) for older WebViews
        initialColorsCss = WebUIColors.toCssVars(myThemeColors),
        extraBridges = listOf(
            WebUIJavascriptBridge.of(name = "my_bridge", instance = myBridgeObject),
        ),
    ),
)
```

- **Live insets & theme updates**: call `session.updateInsets(WebUIInsets.Custom(top, bottom, left, right))` when window insets change (for WebViews below `WebViewVersionUtil.MIN_INSETS_VERSION`), and `session.updateColorsCss(newCss)` whenever theme or Monet colors change (pass `""` to remove injected color variables).
- **File chooser result**: forward `ActivityResult` via `session.submitFileChooserResult(requestId, WebUIFileChooserHelper.extractUris(resultCode, data))`.
- **Per-module document tasks**: use `WebUILauncher.createDocumentIntent(context, WebUIActivity::class.java, moduleId)` together with `android:documentLaunchMode="intoExisting"` in your manifest, and parse the target with `WebUILauncher.parseModuleId(intent)`.
