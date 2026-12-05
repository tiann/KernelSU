package me.weishu.kernelsu.ui.webui

import android.graphics.Bitmap
import android.util.Log
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import me.weishu.kernelsu.R
import me.weishu.kernelsu.data.model.Module
import me.weishu.kernelsu.data.repository.ModuleRepositoryImpl
import me.weishu.kernelsu.data.repository.SettingsRepositoryImpl
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.theme.AppSettings
import me.weishu.kernelsu.ui.util.module.Shortcut
import me.weishu.kernelsu.ui.viewmodel.SuperUserViewModel
import me.weishu.kernelsu.webui.config.WebUIInsets
import me.weishu.kernelsu.webui.config.WebUIModuleTarget
import me.weishu.kernelsu.webui.config.WebUISessionConfig
import me.weishu.kernelsu.webui.launch.WebUILauncher
import me.weishu.kernelsu.webui.session.WebUISession

private const val TAG = "WebUIActivity"

/**
 * Owns the WebUI session lifecycle: validates the requested module, creates the session and keeps
 * its injected colours CSS in sync with the current theme. Returns null until the session exists or
 * when creation fails.
 */
@Composable
internal fun rememberWebUISession(
    activity: ComponentActivity,
    appSettings: AppSettings,
    uiMode: UiMode,
    initialInsets: WebUIInsets,
    onFinish: () -> Unit,
): WebUISession? {
    val settingsRepo = remember { SettingsRepositoryImpl() }
    var session by remember { mutableStateOf<WebUISession?>(null) }
    val monetCss by MonetColorsProvider.colorsCssFlow.collectAsStateWithLifecycle()
    val effectiveColorsCss = computeEffectiveColorsCss(appSettings, uiMode, monetCss)
    // Remember the latest CSS so the one-shot session creation below reads the current theme
    // without recomputing it from the (possibly stale) provider snapshot.
    val currentColorsCss by rememberUpdatedState(effectiveColorsCss)
    // The creation effect runs once; read the newest callback instead of the captured instance.
    val currentOnFinish by rememberUpdatedState(onFinish)

    LaunchedEffect(Unit) {
        val moduleId = WebUILauncher.parseModuleId(activity.intent)
        if (moduleId == null) {
            Toast.makeText(
                activity,
                activity.getString(R.string.webui_invalid_module_id),
                Toast.LENGTH_SHORT,
            ).show()
            currentOnFinish()
            return@LaunchedEffect
        }

        // Validation and icon decoding both hit disk, so do them in a single IO hop to avoid
        // bouncing between the main thread and the IO pool.
        val loaded = when (val result = withContext(Dispatchers.IO) { loadModulePage(activity, moduleId) }) {
            is ModuleLoad.Missing -> {
                Toast.makeText(
                    activity,
                    activity.getString(R.string.no_such_module, moduleId),
                    Toast.LENGTH_SHORT,
                ).show()
                currentOnFinish()
                return@LaunchedEffect
            }

            is ModuleLoad.Unavailable -> {
                Toast.makeText(
                    activity,
                    activity.getString(R.string.module_unavailable, result.name),
                    Toast.LENGTH_SHORT,
                ).show()
                currentOnFinish()
                return@LaunchedEffect
            }

            is ModuleLoad.Ready -> result
        }

        WebUILauncher.setTaskDescription(activity, loaded.module.name, loaded.iconBitmap)

        WebUISession.setWebContentsDebuggingEnabled(settingsRepo.enableWebDebugging)

        session = try {
            WebUISession.create(
                context = activity,
                target = WebUIModuleTarget(id = moduleId),
                platform = KernelSUWebUIPlatform.get(activity),
                config = WebUISessionConfig(initialColorsCss = currentColorsCss, initialInsets = initialInsets),
            )
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.e(TAG, "Failed to create WebUI session", e)
            Toast.makeText(
                activity,
                activity.getString(R.string.webui_init_failed),
                Toast.LENGTH_SHORT,
            ).show()
            currentOnFinish()
            null
        }
    }

    val activeSession = session
    DisposableEffect(activeSession) {
        onDispose { activeSession?.destroy() }
    }

    LaunchedEffect(activeSession, effectiveColorsCss) {
        activeSession?.updateColorsCss(effectiveColorsCss)
    }

    return activeSession
}

private fun computeEffectiveColorsCss(appSettings: AppSettings, uiMode: UiMode, monetCss: String): String =
    if (appSettings.colorMode.value in 3..6 || uiMode == UiMode.Material) monetCss else ""

/** The outcome of validating a module before its page can be hosted. */
private sealed interface ModuleLoad {
    data class Ready(val module: Module, val iconBitmap: Bitmap?) : ModuleLoad
    object Missing : ModuleLoad
    data class Unavailable(val name: String) : ModuleLoad
}

private suspend fun loadModulePage(activity: ComponentActivity, moduleId: String): ModuleLoad {
    val repo = ModuleRepositoryImpl()
    val modules = repo.getModules().getOrDefault(emptyList())
    val module = modules.find { it.id == moduleId } ?: return ModuleLoad.Missing
    if (!module.hasWebUi || !module.enabled || module.update || module.remove) {
        return ModuleLoad.Unavailable(module.name)
    }
    if (SuperUserViewModel.apps.isEmpty()) {
        SuperUserViewModel().fetchAppList()
    }
    val iconUri = module.webUiIconPath?.takeIf { it.isNotBlank() }?.let { "su:$it" }
    val iconBitmap = Shortcut.loadShortcutBitmap(activity, iconUri)
    return ModuleLoad.Ready(module, iconBitmap)
}
