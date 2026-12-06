package me.weishu.kernelsu.webui.session

import java.util.Locale
import java.util.concurrent.atomic.AtomicBoolean

enum class LoadState { Initializing, LoadingPage, Ready, Crashed }

/** Desired system bars theme requested by the WebUI page. */
enum class WebUISystemBarTheme {
    /** Follow the host application's current light/dark theme. */
    Auto,

    /** Light page background (dark status and navigation bar icons). */
    Light,

    /** Dark page background (light status and navigation bar icons). */
    Dark;

    companion object {
        fun parse(value: String?): WebUISystemBarTheme = when (value?.trim()?.lowercase(Locale.ROOT)) {
            "light" -> Light
            "dark" -> Dark
            else -> Auto
        }
    }
}

/**
 * A pending JavaScript dialog. The completion callbacks are guarded by an [AtomicBoolean] so a
 * double answer (for example, the host dismissing while the user also confirms) only takes effect
 * once.
 */
sealed interface WebUIDialogRequest {
    val id: Long
    val message: String

    fun cancel()

    data class Alert(
        override val id: Long,
        override val message: String,
        private val onDone: () -> Unit,
    ) : WebUIDialogRequest {
        private val done = AtomicBoolean(false)
        fun dismiss() {
            if (done.compareAndSet(false, true)) onDone()
        }

        override fun cancel() = dismiss()
    }

    data class Confirm(
        override val id: Long,
        override val message: String,
        private val onResult: (Boolean) -> Unit,
    ) : WebUIDialogRequest {
        private val done = AtomicBoolean(false)
        fun confirm() {
            if (done.compareAndSet(false, true)) onResult(true)
        }

        override fun cancel() {
            if (done.compareAndSet(false, true)) onResult(false)
        }
    }

    data class Prompt(
        override val id: Long,
        override val message: String,
        val defaultValue: String,
        private val onConfirm: (String) -> Unit,
        private val onCancel: () -> Unit,
    ) : WebUIDialogRequest {
        private val done = AtomicBoolean(false)
        fun confirm(value: String) {
            if (done.compareAndSet(false, true)) onConfirm(value)
        }

        override fun cancel() {
            if (done.compareAndSet(false, true)) onCancel()
        }
    }
}

data class WebUISessionState(
    val loadState: LoadState = LoadState.Initializing,
    val canGoBack: Boolean = false,
    val isEdgeToEdge: Boolean = false,
    val isFullScreen: Boolean = false,
    val systemBarTheme: WebUISystemBarTheme = WebUISystemBarTheme.Auto,
    val activeDialog: WebUIDialogRequest? = null,
) {
    val isLoading: Boolean
        get() = loadState == LoadState.Initializing || loadState == LoadState.LoadingPage
}
