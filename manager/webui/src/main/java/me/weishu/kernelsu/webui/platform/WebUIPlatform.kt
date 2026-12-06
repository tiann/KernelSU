package me.weishu.kernelsu.webui.platform

import android.content.Context
import me.weishu.kernelsu.webui.policy.WebUINavigationPolicy

/**
 * The bundle of host capabilities a [me.weishu.kernelsu.webui.session.WebUISession] is built from.
 *
 * Every capability is a seam with a working default, so a host can start with
 * [WebUIPlatform.default] and override only the pieces it cares about.
 */
class WebUIPlatform private constructor(
    val shellBackend: WebUIShellBackend,
    val fileSystemFactory: WebUIFileSystemFactory,
    val moduleInfoProvider: WebUIModuleInfoProvider,
    val packageProvider: WebUIPackageProvider,
    val downloadSink: WebUIDownloadSink,
    val navigationPolicy: WebUINavigationPolicy,
) {
    class Builder(appContext: Context) {
        private val context: Context = appContext.applicationContext ?: appContext
        private var shellBackend: WebUIShellBackend = LibsuShellBackend()
        private var fileSystemFactory: WebUIFileSystemFactory? = null
        private var moduleInfoProvider: WebUIModuleInfoProvider = ModulePropInfoProvider()
        private var packageProvider: WebUIPackageProvider = DefaultPackageProvider(context)
        private var downloadSink: WebUIDownloadSink = MediaStoreDownloadSink(context)
        private var navigationPolicy: WebUINavigationPolicy = WebUINavigationPolicy.Default

        fun setShellBackend(value: WebUIShellBackend) = apply { shellBackend = value }

        @Suppress("unused")
        fun setFileSystemFactory(value: WebUIFileSystemFactory) = apply { fileSystemFactory = value }
        fun setModuleInfoProvider(value: WebUIModuleInfoProvider) = apply { moduleInfoProvider = value }
        fun setPackageProvider(value: WebUIPackageProvider) = apply { packageProvider = value }
        fun setDownloadSink(value: WebUIDownloadSink) = apply { downloadSink = value }
        fun setNavigationPolicy(value: WebUINavigationPolicy) = apply { navigationPolicy = value }

        fun build(): WebUIPlatform {
            val backend = shellBackend
            return WebUIPlatform(
                shellBackend = backend,
                fileSystemFactory = fileSystemFactory ?: LibsuFileSystemFactory(backend),
                moduleInfoProvider = moduleInfoProvider,
                packageProvider = packageProvider,
                downloadSink = downloadSink,
                navigationPolicy = navigationPolicy,
            )
        }
    }

    companion object {
        fun default(context: Context): WebUIPlatform = Builder(context.applicationContext).build()
    }
}
