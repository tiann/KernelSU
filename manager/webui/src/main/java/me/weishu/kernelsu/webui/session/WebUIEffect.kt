package me.weishu.kernelsu.webui.session

import android.content.Intent

/** One-shot signals a WebUI window emits for its host to act on. */
sealed interface WebUIEffect {
    data class ShowToast(val message: String) : WebUIEffect
    data class SetFullScreen(val enable: Boolean) : WebUIEffect
    data class RequestFileChooser(val requestId: Long, val intent: Intent) : WebUIEffect
    data class OpenExternalUrl(val url: String) : WebUIEffect
    data class ConfirmExternalLink(val url: String) : WebUIEffect
    data object RenderProcessCrashed : WebUIEffect
    data object Exit : WebUIEffect
}
