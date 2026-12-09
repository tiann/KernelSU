package me.weishu.kernelsu.ui.screen.modulerepo

import android.content.Context
import android.graphics.BitmapFactory
import android.net.Uri
import android.util.LruCache
import android.widget.Toast
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import me.weishu.kernelsu.Natives
import me.weishu.kernelsu.R
import me.weishu.kernelsu.data.model.RepoRelease
import me.weishu.kernelsu.data.registry.DownloadVerificationException
import me.weishu.kernelsu.data.registry.ExpectedFile
import me.weishu.kernelsu.data.registry.RegistryUrls
import me.weishu.kernelsu.data.script.ScriptRepository
import me.weishu.kernelsu.data.script.ScriptRunRecord
import me.weishu.kernelsu.ksuApp
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.component.svg.SvgInput
import me.weishu.kernelsu.ui.component.svg.renderSvg
import me.weishu.kernelsu.ui.navigation3.LocalNavigator
import me.weishu.kernelsu.ui.navigation3.Route
import me.weishu.kernelsu.ui.screen.flash.FlashIt
import me.weishu.kernelsu.ui.screen.scriptrun.ScriptRunArg
import me.weishu.kernelsu.ui.util.DownloadManager
import me.weishu.kernelsu.ui.util.download
import me.weishu.kernelsu.ui.util.readBody
import me.weishu.kernelsu.ui.viewmodel.ModuleRepoDetailViewModel
import me.weishu.kernelsu.ui.viewmodel.ModuleRepoViewModel
import me.weishu.kernelsu.ui.viewmodel.ModuleViewModel
import okhttp3.Request
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap

@Composable
fun ModuleRepoScreen(installedVm: ModuleViewModel) {
    val navigator = LocalNavigator.current
    val viewModel = viewModel<ModuleRepoViewModel>()
    val uiState by viewModel.uiState.collectAsStateWithLifecycle()
    val installedUiState by installedVm.uiState.collectAsStateWithLifecycle()

    LaunchedEffect(Unit) {
        if (uiState.modules.isEmpty()) {
            viewModel.refresh()
        }
        if (!installedUiState.hasLoaded && !installedUiState.isRefreshing) {
            installedVm.fetchModuleList(updateCheck = ModuleViewModel.UpdateCheck.Skip)
        }
    }

    val installedVersions = remember(installedUiState.modules) {
        installedUiState.modules.associate { it.id to it.versionCode }
    }
    val state = remember(uiState, installedVersions) { uiState.copy(installedVersions = installedVersions) }

    val actions = ModuleRepoActions(
        onBack = { navigator.pop() },
        onRefresh = viewModel::refresh,
        onSearchTextChange = viewModel::updateSearchText,
        onClearSearch = { viewModel.updateSearchText("") },
        onSearchStatusChange = viewModel::updateSearchStatus,
        onSetSortOrder = viewModel::setSortOrder,
        onOpenRepoDetail = { module ->
            val args = RepoModuleArg(
                moduleId = module.moduleId,
                moduleName = module.moduleName,
                authors = module.authors,
                authorsList = module.authorList.map { AuthorArg(it.name, it.link) },
                latestVersion = module.latestVersion,
                latestVersionCode = module.latestVersionCode,
                latestReleaseTime = module.latestReleaseTime,
                metamodule = module.metamodule,
                script = module.isScript,
            )
            navigator.push(Route.ModuleRepoDetail(args))
        },
    )

    when (LocalUiMode.current) {
        UiMode.Miuix -> ModuleRepoScreenMiuix(state, actions)
        UiMode.Material -> ModuleRepoScreenMaterial(state, actions)
    }
}

@Composable
fun ModuleRepoDetailScreen(module: RepoModuleArg, installedVm: ModuleViewModel) {
    val navigator = LocalNavigator.current
    val uriHandler = LocalUriHandler.current
    val detailVm = viewModel<ModuleRepoDetailViewModel>(key = "module-repo-detail-${module.moduleId}")
    val detailState by detailVm.state.collectAsStateWithLifecycle()
    val installedUiState by installedVm.uiState.collectAsStateWithLifecycle()

    LaunchedEffect(module.moduleId) {
        if (!installedUiState.hasLoaded && !installedUiState.isRefreshing) {
            installedVm.fetchModuleList(updateCheck = ModuleViewModel.UpdateCheck.Skip)
        }
        detailVm.load(module.moduleId)
    }

    // Scripts are never installed: an installed module of the same id is unrelated.
    val installedVersionCode = if (detailState.detail?.module?.isScript ?: module.script) {
        null
    } else {
        installedUiState.modules.firstOrNull { it.id == module.moduleId }?.versionCode
    }
    val runCount by ScriptRepository.runCount.collectAsStateWithLifecycle()
    // SharedPreferences load from disk on first use: keep it off the main thread.
    val lastRun by produceState<ScriptRunRecord?>(null, module.moduleId, runCount) {
        value = withContext(Dispatchers.IO) { ScriptRepository.history.last(module.moduleId) }
    }
    val state = ModuleRepoDetailUiState(
        module = module,
        lastRun = lastRun,
        detail = detailState.detail,
        loaded = detailState.loaded,
        notInIndex = detailState.notInIndex,
        loadFailed = detailState.loadFailed,
        installedVersionCode = installedVersionCode,
        moduleInstallAllowed = !Natives.isSafeMode && !installedUiState.magiskInstalled,
    )
    // Only web links leave the app; registry documents are validated, this is defence in depth.
    val openUrl: (String) -> Unit = { url -> if (RegistryUrls.isWebUrl(url)) uriHandler.openUri(url) }
    val actions = ModuleRepoDetailActions(
        onBack = { navigator.pop() },
        onOpenWebUrl = { state.webUrl.takeIf { it.isNotEmpty() }?.let(openUrl) },
        onOpenUrl = openUrl,
        onInstallModule = { uri ->
            if (state.isScript) {
                val name = state.detail?.module?.moduleName ?: module.moduleName
                navigator.push(Route.ScriptRun(ScriptRunArg(uri, registryId = module.moduleId, displayName = name)))
            } else {
                navigator.push(Route.Flash(FlashIt.FlashModules(listOf(uri))))
            }
        },
        onRetry = { detailVm.load(module.moduleId, force = true) },
    )

    when (LocalUiMode.current) {
        UiMode.Miuix -> ModuleRepoDetailScreenMiuix(state, actions)
        UiMode.Material -> ModuleRepoDetailScreenMaterial(state, actions)
    }
}

/** UI state of downloading one release ZIP. */
@Stable
class ReleaseDownloadHandle(private val sha256: String, downloadedUri: Uri?) {
    var isDownloading by mutableStateOf(false)
    var progress by mutableIntStateOf(0)
    var downloadedUri by mutableStateOf(downloadedUri)
        private set

    fun setDownloaded(uri: Uri?) {
        downloadedUri = uri
        if (uri != null) verifiedDownloads[sha256] = uri else verifiedDownloads.remove(sha256)
    }
}

/**
 * Verified release ZIPs of this process, keyed by SHA-256, so the Install / Run button survives
 * leaving and reopening the detail page. Callers still check [isDownloadAvailable] before use.
 */
private val verifiedDownloads = ConcurrentHashMap<String, Uri>()

@Composable
fun rememberReleaseDownload(release: RepoRelease): ReleaseDownloadHandle =
    remember(release.zipUrl, release.sha256) {
        ReleaseDownloadHandle(release.sha256, verifiedDownloads[release.sha256])
    }

/**
 * Downloads a release ZIP. The download service only accepts GitHub Release URLs (and their CDN
 * redirect targets) and checks size + SHA-256 before the file is published; on mismatch the
 * file is deleted and an error is shown, so [ReleaseDownloadHandle.downloadedUri] is only set
 * for verified files.
 */
fun CoroutineScope.startReleaseDownload(context: Context, release: RepoRelease, handle: ReleaseDownloadHandle) {
    handle.isDownloading = true
    launch(Dispatchers.IO) {
        download(
            url = release.zipUrl,
            fileName = release.zipName,
            onDownloaded = { uri ->
                handle.isDownloading = false
                handle.setDownloaded(uri)
            },
            onDownloading = { handle.isDownloading = true },
            onProgress = { p -> launch(Dispatchers.Main) { handle.progress = p } },
            expected = ExpectedFile(size = release.zipSize, sha256 = release.sha256),
            onFailed = { failed ->
                Toast.makeText(context, downloadFailureMessage(context, failed, release.zipName), Toast.LENGTH_LONG).show()
            },
        )
        handle.isDownloading = false
    }
}

fun downloadFailureMessage(context: Context, state: DownloadManager.DownloadState, fileName: String): String =
    when (state.verificationFailure) {
        DownloadVerificationException.Reason.URL_NOT_ALLOWED -> context.getString(R.string.module_repo_download_url_blocked)
        DownloadVerificationException.Reason.SIZE_MISMATCH,
        DownloadVerificationException.Reason.SHA256_MISMATCH -> context.getString(R.string.module_repo_download_verify_failed, fileName)

        null -> context.getString(R.string.download_failed_content, fileName)
    }

fun formatFileSize(size: Long): String = when {
    size >= 1024L * 1024L * 1024L -> String.format(Locale.ROOT, "%.1f GB", size / (1024f * 1024f * 1024f))
    size >= 1024L * 1024L -> String.format(Locale.ROOT, "%.1f MB", size / (1024f * 1024f))
    size >= 1024L -> String.format(Locale.ROOT, "%.0f KB", size / 1024f)
    else -> "$size B"
}

/** "abcdef12…34567890" for compact display; the full hash is still selectable in the info text. */
fun shortHash(hash: String, head: Int = 12, tail: Int = 8): String =
    if (hash.length <= head + tail + 1) hash else hash.take(head) + "…" + hash.takeLast(tail)

private const val MAX_ICON_BYTES = 512L * 1024
private const val ICON_DECODE_PX = 192
private val iconCache = LruCache<String, ImageBitmap>(128)

private val iconClient by lazy {
    // Icons are content-hashed registry assets: no redirects, registry origin only.
    ksuApp.okhttpClient.newBuilder().followRedirects(false).followSslRedirects(false).build()
}

private suspend fun loadRegistryIcon(url: String): ImageBitmap? {
    if (!RegistryUrls.isAllowedRestrictedResource(url, RegistryUrls.DEFAULT_BASE_URL)) return null
    return runCatching {
        val (bytes, svg) = iconClient.newCall(Request.Builder().url(url).build()).readBody { body ->
            val source = body.source()
            if (source.request(MAX_ICON_BYTES + 1)) return@readBody null
            val type = body.contentType()
            val svg = if (type?.type == "image") type.subtype == "svg+xml"
            else Uri.parse(url).path.orEmpty().endsWith(".svg", ignoreCase = true)
            source.readByteArray() to svg
        } ?: return null
        decodeRegistryIcon(bytes, svg)
    }.onFailure { if (it is CancellationException) throw it }.getOrNull()
}

internal fun decodeRegistryIcon(bytes: ByteArray, svg: Boolean): ImageBitmap? {
    if (svg) {
        val image = renderSvg(bytes, MAX_ICON_BYTES.toInt(), 8192, ICON_DECODE_PX, SvgInput.Readme)
        if (image != null) return image.bitmap.asImageBitmap()
    }
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
    var sample = 1
    // Bound the larger side so very wide or tall images are downsampled too.
    while (maxOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= ICON_DECODE_PX) sample *= 2
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample })
        ?.asImageBitmap()
}

internal class RepoIconLoader(
    private val scope: CoroutineScope,
    private val fetchIcon: suspend (String) -> ImageBitmap?,
) {
    private val inFlight = HashMap<String, Request>()

    private inner class Request(url: String) {
        var waiters = 0
        val result = scope.async(start = CoroutineStart.LAZY) {
            val bitmap = fetchIcon(url) ?: return@async null
            synchronized(inFlight) {
                if (inFlight[url] === this@Request) iconCache.put(url, bitmap)
                bitmap
            }
        }
    }

    fun cached(url: String): ImageBitmap? = iconCache.get(url)

    suspend fun load(url: String): ImageBitmap? {
        val request = synchronized(inFlight) {
            cached(url)?.let { return it }
            val pending = inFlight[url]?.takeUnless { it.result.isCompleted } ?: Request(url).also {
                inFlight[url] = it
            }
            pending.waiters++
            pending
        }
        try {
            return request.result.await()
        } finally {
            val cancelRequest = synchronized(inFlight) {
                --request.waiters == 0 && inFlight.remove(url, request)
            }
            if (cancelRequest) request.result.cancel()
        }
    }
}

@Composable
internal fun rememberRepoIconLoader(): RepoIconLoader {
    // The screen owns shared requests, and each row keeps its request alive while awaiting it.
    val scope = rememberCoroutineScope()
    return remember(scope) {
        RepoIconLoader(scope) { url -> withContext(Dispatchers.IO) { loadRegistryIcon(url) } }
    }
}

/** Module icon from the registry; renders nothing until it loads. */
@Composable
internal fun RepoModuleIcon(loader: RepoIconLoader, url: String?, modifier: Modifier = Modifier, size: Dp = 24.dp) {
    if (url == null) return
    var bitmap by remember(loader, url) { mutableStateOf(loader.cached(url)) }
    LaunchedEffect(loader, url) {
        if (bitmap == null) bitmap = loader.load(url)
    }
    bitmap?.let {
        Image(
            bitmap = it,
            contentDescription = null,
            modifier = modifier
                .size(size)
                .clip(RoundedCornerShape(6.dp)),
        )
    }
}
