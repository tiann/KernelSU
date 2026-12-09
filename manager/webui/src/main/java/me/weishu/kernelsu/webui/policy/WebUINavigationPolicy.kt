package me.weishu.kernelsu.webui.policy

import android.net.Uri

/** What the host should do with a top-level navigation. */
sealed interface NavigationDecision {
    data object AllowInWebView : NavigationDecision
    data object OpenExternally : NavigationDecision
    data object Block : NavigationDecision
}

/**
 * The seam that decides whether a navigation or subresource is allowed.
 *
 * [Default] is deliberately permissive: it reproduces the historical behaviour where the WebUI can
 * reach anything the WebView can. Root-privilege and external-resource interception are a separate
 * problem that will be layered on later, so this interface exists now but stays out of the way.
 */
interface WebUINavigationPolicy {
    fun onTopLevelNavigation(url: Uri, trustedDomain: String): NavigationDecision =
        NavigationDecision.AllowInWebView

    fun allowSubresourceRequest(url: Uri, trustedDomain: String): Boolean = true

    companion object {
        /** Allows every top-level navigation and every subresource. */
        val Default: WebUINavigationPolicy = object : WebUINavigationPolicy {
            override fun onTopLevelNavigation(url: Uri, trustedDomain: String): NavigationDecision =
                defaultDecision()

            override fun allowSubresourceRequest(url: Uri, trustedDomain: String): Boolean =
                defaultAllowsSubresource()
        }

        internal fun defaultDecision(): NavigationDecision = NavigationDecision.AllowInWebView

        internal fun defaultAllowsSubresource(): Boolean = true
    }
}
