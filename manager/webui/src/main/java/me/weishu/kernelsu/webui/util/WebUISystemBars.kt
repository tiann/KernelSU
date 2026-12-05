package me.weishu.kernelsu.webui.util

import android.view.Window
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

/** Small helpers for the immersive full-screen mode requested by \`ksu.fullScreen\`. */
object WebUISystemBars {
    fun hideSystemUI(window: Window) {
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        controller.hide(WindowInsetsCompat.Type.systemBars())
        controller.systemBarsBehavior =
            WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
    }

    fun showSystemUI(window: Window) {
        WindowInsetsControllerCompat(window, window.decorView)
            .show(WindowInsetsCompat.Type.systemBars())
    }

    fun setFullScreen(window: Window, enable: Boolean) {
        if (enable) hideSystemUI(window) else showSystemUI(window)
    }

    /** Sets whether the status bar icons are dark (light background) or light (dark background). */
    @Suppress("unused")
    fun setLightStatusBars(window: Window, isLight: Boolean) {
        WindowInsetsControllerCompat(window, window.decorView).isAppearanceLightStatusBars = isLight
    }
}
