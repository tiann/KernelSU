package me.weishu.kernelsu.webui.config

/**
 * Identifies a module whose WebUI is being hosted. The default paths follow the KernelSU layout so
 * that a host only has to know the module id.
 */
data class WebUIModuleTarget(
    val id: String,
    val modDir: String = "/data/adb/modules/$id",
    val webRoot: String = "$modDir/webroot",
)
