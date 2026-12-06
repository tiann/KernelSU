package me.weishu.kernelsu.ui.webui

import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.view.ViewGroup
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.net.toUri
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.component.ObserveAsEvents
import me.weishu.kernelsu.ui.theme.AppSettings
import me.weishu.kernelsu.ui.theme.KernelSUTheme
import me.weishu.kernelsu.webui.config.WebUIInsets
import me.weishu.kernelsu.webui.session.WebUIEffect
import me.weishu.kernelsu.webui.session.WebUISession
import me.weishu.kernelsu.webui.session.WebUISessionState
import me.weishu.kernelsu.webui.session.WebUISystemBarTheme
import me.weishu.kernelsu.webui.util.WebUIFileChooserHelper
import me.weishu.kernelsu.webui.util.WebUISystemBars
import me.weishu.kernelsu.webui.util.WebViewVersionUtil
import top.yukonga.miuix.kmp.basic.InfiniteProgressIndicator

/** A stable placeholder so the loading state can be observed before a session exists. */
private val EmptySessionState = MutableStateFlow(WebUISessionState())

@Composable
fun WebUIScreen(
    activity: ComponentActivity,
    appSettings: AppSettings,
    uiMode: UiMode,
    onFinish: () -> Unit,
) {
    val useNativeEnvInsets = remember(activity) {
        WebViewVersionUtil.detect(activity).majorVersion >= WebViewVersionUtil.MIN_INSETS_VERSION
    }
    // Keep the session outside KernelSUTheme so switching uiMode does not dispose and reload the WebView.
    val session = rememberWebUISession(
        activity = activity,
        appSettings = appSettings,
        uiMode = uiMode,
        initialInsets = if (useNativeEnvInsets) WebUIInsets.NativeEnv else WebUIInsets.Custom.ZERO,
        onFinish = onFinish,
    )
    val state by (session?.state ?: EmptySessionState).collectAsStateWithLifecycle()
    val darkMode = appSettings.colorMode.isDark ||
            (appSettings.colorMode.isSystem && isSystemInDarkTheme())
    val systemBarDark = when (state.systemBarTheme) {
        WebUISystemBarTheme.Auto -> darkMode
        WebUISystemBarTheme.Dark -> true
        WebUISystemBarTheme.Light -> false
    }
    val currentOnFinish by rememberUpdatedState(onFinish)
    val webViewSlot = remember(activity) {
        movableContentOf<WebUISession, WebUISessionState, Boolean> { activeSession, activeState, nativeInsets ->
            WebUISessionContent(
                session = activeSession,
                state = activeState,
                activity = activity,
                onFinish = { currentOnFinish() },
            )
            if (!nativeInsets) {
                HandleManualInsets(activeSession)
            }
        }
    }

    val content: @Composable () -> Unit = {
        Box(modifier = Modifier.fillMaxSize()) {
            if (session != null) {
                webViewSlot(session, state, useNativeEnvInsets)
            }
            // One overlay covers both "session still being created" and "page still loading", so
            // the mask never flashes off between the two phases.
            AnimatedVisibility(
                visible = session == null || state.isLoading,
                enter = fadeIn(),
                exit = fadeOut(animationSpec = tween(250)),
            ) {
                WebUILoadingMask()
            }
            // Composed unconditionally so a dismissed dialog can run its exit animation.
            WebUIDialog(state.activeDialog)
        }
    }

    CompositionLocalProvider(LocalUiMode provides uiMode) {
        KernelSUTheme(appSettings = appSettings, uiMode = uiMode) {
            // Re-apply transparent system bars whenever the resolved light/dark mode flips or
            // the page requests another system bar theme, so the window stays edge-to-edge
            // without recreating the Activity. This runs after KernelSUTheme's own dark-theme
            // effect, so a page-driven change is not overwritten on a theme switch.
            LaunchedEffect(darkMode, systemBarDark, uiMode) {
                activity.enableEdgeToEdge(
                    statusBarStyle = SystemBarStyle.auto(
                        Color.TRANSPARENT,
                        Color.TRANSPARENT,
                    ) { systemBarDark },
                    navigationBarStyle = SystemBarStyle.auto(
                        Color.TRANSPARENT,
                        Color.TRANSPARENT,
                    ) { systemBarDark },
                )
                activity.window.isNavigationBarContrastEnforced = false
            }

            when (uiMode) {
                UiMode.Miuix -> top.yukonga.miuix.kmp.basic.Surface(
                    modifier = Modifier.fillMaxSize(),
                    content = { content() },
                )

                UiMode.Material -> Surface(
                    modifier = Modifier.fillMaxSize(),
                    content = { content() },
                )
            }
        }
    }
}

@Composable
private fun WebUISessionContent(
    session: WebUISession,
    state: WebUISessionState,
    activity: ComponentActivity,
    onFinish: () -> Unit,
) {
    val launchFile = rememberFileLauncher { requestId, uris ->
        session.submitFileChooserResult(requestId, uris)
    }

    BackHandler(enabled = state.canGoBack) {
        session.goBack()
    }

    ObserveAsEvents(session.effects) { effect ->
        when (effect) {
            is WebUIEffect.ShowToast -> Toast.makeText(activity, effect.message, Toast.LENGTH_SHORT).show()
            is WebUIEffect.RequestFileChooser -> launchFile(effect.requestId, effect.intent)
            is WebUIEffect.OpenExternalUrl -> openExternalUrl(activity, effect.url)
            WebUIEffect.RenderProcessCrashed -> {
                Toast.makeText(
                    activity,
                    activity.getString(R.string.webui_render_process_crashed),
                    Toast.LENGTH_SHORT,
                ).show()
                onFinish()
            }

            WebUIEffect.Exit -> onFinish()
        }
    }

    var hasAppliedFullScreen by remember(activity) { mutableStateOf(false) }
    LaunchedEffect(state.isFullScreen) {
        if (state.isFullScreen || hasAppliedFullScreen) {
            hasAppliedFullScreen = true
            WebUISystemBars.setFullScreen(activity.window, state.isFullScreen)
        }
    }

    Box(modifier = Modifier.fillMaxSize()) {
        val webViewModifier = Modifier
            .fillMaxSize()
            .then(
                if (!state.isEdgeToEdge && !state.isFullScreen) {
                    Modifier.safeDrawingPadding()
                } else {
                    Modifier
                }
            )

        Box(modifier = webViewModifier) {
            WebViewContainer(session = session)
        }
    }

    HandleWebViewLifecycle(session)
    HandleConfigurationChanges(session)
}

@Composable
private fun HandleManualInsets(session: WebUISession) {
    val density = LocalDensity.current
    val layoutDirection = LocalLayoutDirection.current
    val deviceInsets = WindowInsets.safeDrawing
    LaunchedEffect(session, density, layoutDirection, deviceInsets) {
        snapshotFlow {
            WebUIInsets.Custom(
                top = (deviceInsets.getTop(density) / density.density).toInt(),
                bottom = (deviceInsets.getBottom(density) / density.density).toInt(),
                left = (deviceInsets.getLeft(density, layoutDirection) / density.density).toInt(),
                right = (deviceInsets.getRight(density, layoutDirection) / density.density).toInt(),
            )
        }.distinctUntilChanged().collect { newInsets ->
            session.updateInsets(newInsets)
        }
    }
}

@Composable
private fun WebViewContainer(
    session: WebUISession,
) {
    val webView = session.webView
    AndroidView(
        modifier = Modifier.fillMaxSize(),
        factory = { _ ->
            // Reparent safely: the WebView may still be attached to a stale parent while the
            // composition is rebuilt, and adding it again without detaching throws.
            (webView.parent as? ViewGroup)?.removeView(webView)
            webView.apply {
                layoutParams = ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT
                )
            }
        },
        update = {},
    )
    LaunchedEffect(session) {
        session.loadHomePage(waitForLayout = true)
    }
}

@Composable
private fun WebUILoadingMask(modifier: Modifier = Modifier) {
    when (LocalUiMode.current) {
        UiMode.Miuix -> top.yukonga.miuix.kmp.basic.Surface(modifier = modifier.fillMaxSize()) {
            Box(
                modifier = Modifier.fillMaxSize(),
                contentAlignment = Alignment.Center
            ) {
                InfiniteProgressIndicator()
            }
        }

        UiMode.Material -> Surface(modifier = modifier.fillMaxSize()) {
            Box(
                modifier = Modifier.fillMaxSize(),
                contentAlignment = Alignment.Center
            ) {
                LoadingIndicator()
            }
        }
    }
}

/**
 * Hoisted on purpose: `rememberLauncherForActivityResult` keys its registration effect on the
 * contract instance, and [ActivityResultContracts.StartActivityForResult] has no equals, so a new
 * instance per composition would unregister and re-register the launcher - unregistering drops a
 * result the registry is still holding.
 */
private val START_ACTIVITY_FOR_RESULT = ActivityResultContracts.StartActivityForResult()

@Composable
private fun rememberFileLauncher(onResult: (Long, Array<Uri>?) -> Unit): (Long, Intent) -> Unit {
    var pendingRequestId by rememberSaveable { mutableStateOf<Long?>(null) }
    val currentOnResult by rememberUpdatedState(onResult)
    val launcher = rememberLauncherForActivityResult(
        contract = START_ACTIVITY_FOR_RESULT
    ) { result ->
        val requestId = pendingRequestId
        if (requestId != null) {
            currentOnResult(requestId, WebUIFileChooserHelper.extractUris(result.resultCode, result.data))
            pendingRequestId = null
        }
    }

    return remember(launcher) {
        { requestId, intent ->
            if (pendingRequestId != null) {
                // The registry answers every launch of a key through one callback and carries no
                // launch identity, so a second chooser on screen would have its result delivered
                // as if it belonged to this request. Answer the page with "cancelled" instead.
                currentOnResult(requestId, null)
            } else {
                pendingRequestId = requestId
                try {
                    launcher.launch(intent)
                } catch (_: Exception) {
                    currentOnResult(requestId, null)
                    pendingRequestId = null
                }
            }
        }
    }
}

private fun openExternalUrl(activity: Activity, url: String) {
    try {
        activity.startActivity(Intent(Intent.ACTION_VIEW, url.toUri()))
    } catch (_: Exception) {
        Toast.makeText(
            activity,
            activity.getString(R.string.webui_failed_to_open_link, url),
            Toast.LENGTH_SHORT,
        ).show()
    }
}

@Composable
private fun HandleWebViewLifecycle(session: WebUISession) {
    val lifecycleOwner = LocalLifecycleOwner.current

    DisposableEffect(lifecycleOwner, session) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_RESUME -> session.onResume()
                Lifecycle.Event.ON_PAUSE -> session.onPause()
                else -> {}
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }
}

@Composable
private fun HandleConfigurationChanges(session: WebUISession) {
    val configuration = LocalConfiguration.current
    LaunchedEffect(configuration.fontScale, session) {
        session.setTextZoom((configuration.fontScale * 100).toInt())
    }
}
