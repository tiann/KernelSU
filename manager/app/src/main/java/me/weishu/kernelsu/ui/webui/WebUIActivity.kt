package me.weishu.kernelsu.ui.webui

import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.res.Configuration
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import me.weishu.kernelsu.data.repository.SettingsRepositoryImpl
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.theme.ThemeController
import me.weishu.kernelsu.webui.launch.WebUILauncher

private val THEME_PREF_KEYS = setOf(
    "color_mode",
    "miuix_monet",
    "miuix_pure_black",
    "key_color",
    "color_style",
    "color_spec",
    "ui_mode",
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
            WebUIScreen(
                activity = this@WebUIActivity,
                appSettings = appSettingsState,
                uiMode = uiModeState,
                onFinish = ::finish,
            )
        }
    }

    override fun onDestroy() {
        super.onDestroy()
        val prefs = getSharedPreferences("settings", MODE_PRIVATE)
        prefs.unregisterOnSharedPreferenceChangeListener(prefsListener)
    }
}

fun createWebUIIntent(context: Context, moduleId: String): Intent =
    WebUILauncher.createDocumentIntent(context, WebUIActivity::class.java, moduleId)
