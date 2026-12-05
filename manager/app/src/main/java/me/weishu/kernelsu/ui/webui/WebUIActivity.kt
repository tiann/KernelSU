package me.weishu.kernelsu.ui.webui

import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.res.Configuration
import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import me.weishu.kernelsu.data.repository.SettingsRepositoryImpl
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.theme.KernelSUTheme
import me.weishu.kernelsu.ui.theme.ThemeController
import me.weishu.kernelsu.webui.launch.WebUILauncher
import me.weishu.kernelsu.webui.session.WebUIStatusBarTheme

private val THEME_PREF_KEYS = setOf(
    "color_mode", "miuix_monet", "key_color", "color_style", "color_spec", "ui_mode",
)

class WebUIActivity : ComponentActivity() {

    private val settingsRepo = SettingsRepositoryImpl()

    // Held as Compose state so a theme setting change re-themes the window in place instead of
    // recreating the Activity (which would tear down the live WebView session and reload the page).
    private var appSettingsState by mutableStateOf(ThemeController.getAppSettings(settingsRepo))
    private var uiModeState by mutableStateOf(UiMode.fromValue(settingsRepo.uiMode))
    private var lastNightMode: Int = Configuration.UI_MODE_NIGHT_UNDEFINED

    private val prefsListener = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
        if (key in THEME_PREF_KEYS) {
            appSettingsState = ThemeController.getAppSettings(settingsRepo)
            uiModeState = UiMode.fromValue(settingsRepo.uiMode)
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        val appSettings = ThemeController.getAppSettings(settingsRepo)
        if (!appSettings.colorMode.isSystem) return

        val newNightMode = newConfig.uiMode and Configuration.UI_MODE_NIGHT_MASK
        if (newNightMode != lastNightMode) {
            lastNightMode = newNightMode
            appSettingsState = appSettings
            uiModeState = UiMode.fromValue(settingsRepo.uiMode)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        window.isNavigationBarContrastEnforced = false

        super.onCreate(savedInstanceState)

        lastNightMode = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK

        val prefs = getSharedPreferences("settings", MODE_PRIVATE)
        prefs.registerOnSharedPreferenceChangeListener(prefsListener)

        setContent {
            val appSettings = appSettingsState
            val uiMode = uiModeState
            val darkMode = appSettings.colorMode.isDark ||
                    (appSettings.colorMode.isSystem && isSystemInDarkTheme())
            var statusBarTheme by remember { mutableStateOf(WebUIStatusBarTheme.Auto) }
            val statusBarDark = when (statusBarTheme) {
                WebUIStatusBarTheme.Auto -> darkMode
                WebUIStatusBarTheme.Dark -> true
                WebUIStatusBarTheme.Light -> false
            }
            CompositionLocalProvider(LocalUiMode provides uiMode) {
                KernelSUTheme(appSettings = appSettings, uiMode = uiMode) {
                    // Re-apply transparent system bars whenever the resolved light/dark mode flips or
                    // the page requests another status bar theme, so the window stays edge-to-edge
                    // without recreating the Activity. This runs after KernelSUTheme's own dark-theme
                    // effect, so a page-driven change is not overwritten on a theme switch.
                    LaunchedEffect(darkMode, statusBarDark) {
                        this@WebUIActivity.enableEdgeToEdge(
                            statusBarStyle = SystemBarStyle.auto(
                                Color.TRANSPARENT,
                                Color.TRANSPARENT
                            ) { statusBarDark },
                            navigationBarStyle = SystemBarStyle.auto(
                                Color.TRANSPARENT,
                                Color.TRANSPARENT
                            ) { darkMode },
                        )
                        this@WebUIActivity.window.isNavigationBarContrastEnforced = false
                    }
                    WebUIScreen(
                        activity = this@WebUIActivity,
                        appSettings = appSettings,
                        uiMode = uiMode,
                        onFinish = ::finish,
                        onStatusBarThemeChanged = { statusBarTheme = it },
                    )
                }
            }
        }
    }

    override fun onDestroy() {
        super.onDestroy()
        val prefs = getSharedPreferences("settings", MODE_PRIVATE)
        prefs.unregisterOnSharedPreferenceChangeListener(prefsListener)
    }
}

fun createWebuiIntent(context: Context, moduleId: String): Intent =
    WebUILauncher.createDocumentIntent(context, WebUIActivity::class.java, moduleId)
