package me.weishu.kernelsu.webui.launch

import android.app.Activity
import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build

/** Helpers to build the launcher intent for a module's WebUI and describe its task. */
object WebUILauncher {
    fun createDocumentIntent(
        context: Context,
        activityClass: Class<out Activity>,
        moduleId: String,
    ): Intent {
        val canonicalUri = Uri.Builder()
            .scheme("ksu")
            .authority("webui")
            .appendQueryParameter("id", moduleId)
            .build()
        return Intent(Intent.ACTION_VIEW, canonicalUri, context, activityClass).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NEW_DOCUMENT)
        }
    }

    fun parseModuleId(intent: Intent?): String? = intent?.data?.getQueryParameter("id")?.takeIf { it.isNotBlank() }

    fun setTaskDescription(activity: Activity, label: String, icon: Bitmap?) {
        if (icon != null) {
            @Suppress("DEPRECATION")
            activity.setTaskDescription(ActivityManager.TaskDescription(label, icon))
        } else if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            @Suppress("DEPRECATION")
            activity.setTaskDescription(ActivityManager.TaskDescription(label))
        } else {
            activity.setTaskDescription(ActivityManager.TaskDescription.Builder().setLabel(label).build())
        }
    }
}
