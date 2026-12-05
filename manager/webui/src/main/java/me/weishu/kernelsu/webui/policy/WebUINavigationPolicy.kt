package me.weishu.kernelsu.webui.policy

import android.net.Uri

/** What the host should do with a top-level navigation. */
sealed interface NavigationDecision {
    data object AllowInWebView : NavigationDecision
    data object OpenExternally : NavigationDecision
    data object AskHostConfirmation : NavigationDecision
    data object Block : NavigationDecision
}

/**
 * The seam that decides whether a navigation or subresource is allowed.
 *
 * [Default] is deliberately permissive: it reproduces the historical behaviour where the WebUI can
 * reach anything the WebView can. Root-privilege and external-resource interception are a separate
 * problem that will be layered on later, so this interface exists now but stays out of the way.
 *
 * [StrictOrigin] is an opt-in preset that keeps top-level navigation on the trusted origin and opens
 * everything else externally.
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

        /** Allows only `https://<trustedDomain>` and `about:blank` in the WebView. */
        val StrictOrigin: WebUINavigationPolicy = object : WebUINavigationPolicy {
            override fun onTopLevelNavigation(url: Uri, trustedDomain: String): NavigationDecision =
                strictDecision(url.scheme, url.host, url.toString(), trustedDomain)

            override fun allowSubresourceRequest(url: Uri, trustedDomain: String): Boolean =
                strictAllowsSubresource(url.scheme, url.host, trustedDomain)
        }

        /**
         * Pure decision helper, kept free of [Uri] so it can be unit-tested without the Android
         * framework.
         */
        internal fun strictDecision(
            scheme: String?,
            host: String?,
            url: String,
            trustedDomain: String,
        ): NavigationDecision = when {
            url == "about:blank" -> NavigationDecision.AllowInWebView
            scheme.equals("https", ignoreCase = true) && host == trustedDomain ->
                NavigationDecision.AllowInWebView

            else -> NavigationDecision.OpenExternally
        }

        internal fun strictAllowsSubresource(
            scheme: String?,
            host: String?,
            trustedDomain: String,
        ): Boolean = scheme.equals("https", ignoreCase = true) && host == trustedDomain
    }
}
