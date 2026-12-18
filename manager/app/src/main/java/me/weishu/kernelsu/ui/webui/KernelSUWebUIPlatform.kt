package me.weishu.kernelsu.ui.webui

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.graphics.Bitmap
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.widget.Toast
import androidx.core.app.NotificationCompat
import androidx.core.content.pm.PackageInfoCompat
import kotlinx.coroutines.runBlocking
import me.weishu.kernelsu.R
import me.weishu.kernelsu.data.model.InstalledPackage
import me.weishu.kernelsu.ui.util.AppIconCache
import me.weishu.kernelsu.ui.util.DownloadManager
import me.weishu.kernelsu.ui.util.DownloadService
import me.weishu.kernelsu.ui.util.createRootShell
import me.weishu.kernelsu.ui.util.listModules
import me.weishu.kernelsu.ui.util.withMainUserUid
import me.weishu.kernelsu.ui.viewmodel.SuperUserViewModel
import me.weishu.kernelsu.webui.platform.LibsuShellBackend
import me.weishu.kernelsu.webui.platform.MediaStoreDownloadSink
import me.weishu.kernelsu.webui.platform.WebUIModuleInfoProvider
import me.weishu.kernelsu.webui.platform.WebUIPackageInfo
import me.weishu.kernelsu.webui.platform.WebUIPackageProvider
import me.weishu.kernelsu.webui.platform.WebUIPlatform
import me.weishu.kernelsu.webui.policy.WebUINavigationPolicy
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.ConcurrentHashMap

/**
 * The KernelSU bindings for the :webui runtime: root shells, module metadata, installed packages
 * and the download notification flow. Built once per process and shared by every WebUI window.
 */
object KernelSUWebUIPlatform {
    @Volatile
    private var instance: WebUIPlatform? = null

    fun get(context: Context): WebUIPlatform {
        instance?.let { return it }
        return synchronized(this) {
            instance ?: build(context.applicationContext).also { instance = it }
        }
    }

    private fun build(appContext: Context): WebUIPlatform =
        WebUIPlatform.Builder(appContext)
            .setShellBackend(LibsuShellBackend(::createRootShell))
            .setModuleInfoProvider(moduleInfoProvider())
            .setPackageProvider(packageProvider(appContext))
            .setDownloadSink(KernelSUDownloadSink(appContext))
            .setNavigationPolicy(WebUINavigationPolicy.Default)
            .build()

    /** Exact parity with the historical ksu.moduleInfo(): copy every key plus moduleDir. */
    private fun moduleInfoProvider() = WebUIModuleInfoProvider { target, _ ->
        val moduleInfos = JSONArray(listModules())
        val currentModuleInfo = JSONObject()
        currentModuleInfo.put("moduleDir", target.modDir)
        val moduleId = File(target.modDir).name
        for (i in 0 until moduleInfos.length()) {
            val currentInfo = moduleInfos.getJSONObject(i)
            if (currentInfo.getString("id") != moduleId) {
                continue
            }
            val keys = currentInfo.keys()
            for (key in keys) {
                currentModuleInfo.put(key, currentInfo.get(key))
            }
            break
        }
        currentModuleInfo.toString()
    }

    private fun packageProvider(appContext: Context) = object : WebUIPackageProvider {
        override fun listPackages(): List<WebUIPackageInfo> =
            loadWebUIPackages().map { installed ->
                val pkg = installed.packageInfo
                WebUIPackageInfo(
                    packageName = pkg.packageName,
                    versionName = pkg.versionName ?: "",
                    versionCode = PackageInfoCompat.getLongVersionCode(pkg),
                    appLabel = installed.label,
                    isSystem = (installed.applicationInfo.flags and ApplicationInfo.FLAG_SYSTEM) != 0,
                    uid = installed.uid,
                )
            }

        override fun loadAppIcon(packageName: String, sizePx: Int): Bitmap? {
            val appInfo = loadWebUIPackages()
                .firstOrNull { it.packageName == packageName }
                ?.applicationInfo
                ?: return null
            return AppIconCache.loadIconSync(
                appContext,
                appInfo.withMainUserUid(appContext),
                sizePx
            )
        }
    }

    private fun loadWebUIPackages(): List<InstalledPackage> = runBlocking {
        SuperUserViewModel.loadApps(useCache = true).getOrNull()?.webUIPackages.orEmpty()
    }
}

/**
 * A [MediaStoreDownloadSink] that mirrors every download into the DownloadManager state and the
 * same progress/completion/failure notifications the previous WebUI runtime posted.
 */
private class KernelSUDownloadSink(context: Context) : MediaStoreDownloadSink(context) {
    private val appContext = context.applicationContext
    private val notificationManager = appContext.getSystemService(NotificationManager::class.java)
    private val mainHandler = Handler(Looper.getMainLooper())
    private val fileNames = ConcurrentHashMap<Int, String>()
    private val lastProgress = ConcurrentHashMap<Int, Int>()

    override fun onDownloadStarted(fileName: String, mimeType: String): Any {
        val downloadId = DownloadManager.registerLocalSave(fileName = fileName, mimeType = mimeType)
        fileNames[downloadId] = fileName
        lastProgress[downloadId] = -1
        ensureNotificationChannel()
        notificationManager.notify(
            WEBUI_NOTIFICATION_ID_BASE + downloadId,
            buildProgressNotification(fileName, 0),
        )
        return downloadId
    }

    override fun onDownloadProgress(token: Any?, progress: Int) {
        val downloadId = token as? Int ?: return
        DownloadManager.updateProgress(downloadId, progress)
        val previous = lastProgress[downloadId] ?: -1
        if (progress - previous < 2 && progress != 100) return
        lastProgress[downloadId] = progress
        val fileName = fileNames[downloadId] ?: return
        notificationManager.notify(
            WEBUI_NOTIFICATION_ID_BASE + downloadId,
            buildProgressNotification(fileName, progress),
        )
    }

    override fun onDownloadCompleted(token: Any?, uri: Uri, fileName: String, mimeType: String) {
        val downloadId = token as? Int ?: return
        DownloadManager.markCompleted(downloadId, uri)
        notificationManager.notify(
            WEBUI_NOTIFICATION_ID_BASE + downloadId,
            buildCompletionNotification(downloadId, fileName, uri, mimeType),
        )
        postToast(appContext.getString(R.string.download_complete_content, fileName))
        clear(downloadId)
    }

    override fun onDownloadFailed(token: Any?, fileName: String, error: Throwable) {
        val downloadId = token as? Int ?: return
        DownloadManager.markFailed(downloadId, error.message ?: "Unknown error")
        notificationManager.notify(
            WEBUI_NOTIFICATION_ID_BASE + downloadId,
            buildFailureNotification(fileName),
        )
        postToast(appContext.getString(R.string.download_failed_content, fileName))
        clear(downloadId)
    }

    private fun clear(downloadId: Int) {
        fileNames.remove(downloadId)
        lastProgress.remove(downloadId)
    }

    private fun postToast(message: String) {
        mainHandler.post { Toast.makeText(appContext, message, Toast.LENGTH_SHORT).show() }
    }

    private fun ensureNotificationChannel() {
        notificationManager.createNotificationChannel(
            NotificationChannel(
                DownloadService.CHANNEL_ID,
                appContext.getString(R.string.download_channel_name),
                NotificationManager.IMPORTANCE_LOW,
            )
        )
    }

    private fun buildProgressNotification(fileName: String, progress: Int): Notification =
        NotificationCompat.Builder(appContext, DownloadService.CHANNEL_ID)
            .setContentTitle(appContext.getString(R.string.download_progress_title, fileName))
            .setContentText("$progress%")
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setProgress(100, progress, progress == 0)
            .setOngoing(true)
            .setSilent(true)
            .build()

    private fun buildCompletionNotification(
        downloadId: Int,
        fileName: String,
        contentUri: Uri,
        mimeType: String,
    ): Notification {
        val openIntent = Intent.createChooser(
            Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(contentUri, mimeType)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            },
            appContext.getString(R.string.open),
        ).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        val pendingIntent = PendingIntent.getActivity(
            appContext,
            downloadId,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(appContext, DownloadService.CHANNEL_ID)
            .setContentTitle(appContext.getString(R.string.download_complete_title))
            .setContentText(appContext.getString(R.string.download_complete_content, fileName))
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setAutoCancel(true)
            .setContentIntent(pendingIntent)
            .addAction(
                android.R.drawable.ic_menu_view,
                appContext.getString(R.string.open),
                pendingIntent
            )
            .build()
    }

    private fun buildFailureNotification(fileName: String): Notification =
        NotificationCompat.Builder(appContext, DownloadService.CHANNEL_ID)
            .setContentTitle(appContext.getString(R.string.download_failed_title))
            .setContentText(appContext.getString(R.string.download_failed_content, fileName))
            .setSmallIcon(android.R.drawable.stat_notify_error)
            .setAutoCancel(true)
            .build()

    companion object {
        // A different notification ID range avoids colliding with DownloadService.
        private const val WEBUI_NOTIFICATION_ID_BASE = 200000
    }
}
