package me.weishu.kernelsu.webui.policy

import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView

/**
 * A host hook that gets the first look at every subresource request. Returning `null` lets the
 * request fall through to the built-in handlers.
 */
fun interface WebUIRequestInterceptor {
    fun intercept(view: WebView, request: WebResourceRequest): WebResourceResponse?
}
