package me.weishu.kernelsu.webui.config

import me.weishu.kernelsu.webui.bridge.WebUIJavascriptBridge
import me.weishu.kernelsu.webui.policy.WebUIRequestInterceptor

/**
 * Per-window configuration for a [me.weishu.kernelsu.webui.session.WebUISession].
 *
 * The defaults reproduce the historical KernelSU behaviour; a host can override any part without
 * touching the runtime.
 */
data class WebUISessionConfig(
    val domain: String = DEFAULT_DOMAIN,
    val initialInsets: WebUIInsets = WebUIInsets.NativeEnv,
    val initialColorsCss: String = "",
    val enableDownloads: Boolean = true,
    val enableAppIcons: Boolean = true,
    val enablePackageManager: Boolean = true,
    val transparentBackground: Boolean = true,
    val iconSizePx: Int = DEFAULT_ICON_SIZE_PX,
    val extraInterceptors: List<WebUIRequestInterceptor> = emptyList(),
    val extraBridges: List<WebUIJavascriptBridge> = emptyList(),
) {
    init {
        require(domain.isNotBlank() && DOMAIN_REGEX.matches(domain)) {
            "Invalid WebUI domain: '$domain'"
        }
        require(iconSizePx > 0) {
            "iconSizePx must be positive: $iconSizePx"
        }
    }

    val homePageUrl: String get() = "https://$domain/index.html"

    companion object {
        const val DEFAULT_DOMAIN = "mui.kernelsu.org"
        const val DEFAULT_ICON_SIZE_PX = 512
        private val DOMAIN_REGEX = Regex("^[A-Za-z0-9.-]+$")
    }
}
