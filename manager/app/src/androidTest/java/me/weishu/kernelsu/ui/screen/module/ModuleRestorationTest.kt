package me.weishu.kernelsu.ui.screen.module

import android.os.Build
import android.os.SystemClock
import androidx.activity.compose.LocalActivityResultRegistryOwner
import androidx.activity.result.ActivityResultRegistry
import androidx.activity.result.ActivityResultRegistryOwner
import androidx.activity.result.contract.ActivityResultContract
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
import androidx.core.app.ActivityOptionsCompat
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.ViewModelStoreOwner
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.LocalViewModelStoreOwner
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import me.weishu.kernelsu.data.model.Module
import me.weishu.kernelsu.data.model.ModuleUpdateInfo
import me.weishu.kernelsu.data.repository.ModuleRepository
import me.weishu.kernelsu.data.repository.ModuleRepositoryImpl
import me.weishu.kernelsu.data.repository.SettingsRepository
import me.weishu.kernelsu.data.repository.SettingsRepositoryImpl
import me.weishu.kernelsu.ksuApp
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.component.SearchStatus
import me.weishu.kernelsu.ui.navigation3.LocalNavigator
import me.weishu.kernelsu.ui.navigation3.Route
import me.weishu.kernelsu.ui.navigation3.rememberNavigator
import me.weishu.kernelsu.ui.theme.KernelSUTheme
import me.weishu.kernelsu.ui.theme.ThemeController
import me.weishu.kernelsu.ui.viewmodel.ModuleViewModel
import okhttp3.Call
import okhttp3.Callback
import okhttp3.Request
import okhttp3.Response
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.coroutines.CoroutineContext

class ModuleRestorationTest {
    @get:Rule
    val compose = createComposeRule()

    private val owners = mutableListOf<ModuleOwner>()

    @After
    fun clearViewModels() {
        compose.runOnIdle { owners.forEach { it.viewModelStore.clear() } }
    }

    @Test
    fun reactivationRetriesFailureButKeepsSuccessfulEmptyList() {
        val repo = ScriptedModules()
        val owner = newOwner(repo)
        val permissions = PermissionRequests()
        val active = mutableStateOf(true)
        compose.setContent { TestPage(owner, permissions, active.value) }
        compose.waitUntil(10_000) { repo.requests.get() == 1 }
        repo.failRead()
        compose.waitUntil(10_000) { !owner.model.uiState.value.isRefreshing }
        assertFalse(owner.model.uiState.value.hasLoaded)
        compose.runOnIdle { active.value = false }
        compose.waitForIdle()
        compose.runOnIdle { active.value = true }
        compose.waitUntil(10_000) { repo.requests.get() == 2 }
        repo.replyWith()
        compose.waitUntil(10_000) { !owner.model.uiState.value.isRefreshing }
        assertTrue(owner.model.uiState.value.hasLoaded)

        compose.runOnIdle { active.value = false }
        compose.waitForIdle()
        compose.runOnIdle { active.value = true }
        compose.waitForIdle()
        assertEquals(2, repo.requests.get())
        assertTrue(owner.model.uiState.value.modules.isEmpty())
        assertEquals(if (Build.VERSION.SDK_INT >= 33) 1 else 0, permissions.requests)
    }

    @Test
    fun refreshKeepsVisibleOrderAndNewSearchAppliesEnabledFirst() {
        val repo = ScriptedModules()
        val dispatcher = QueuedListDispatcher()
        val owner = newOwner(repo, dispatcher, sortEnabledFirst = true)
        val model = owner.model
        val first = installedModule.copy(id = "a")
        val second = installedModule.copy(id = "b")
        repo.replyWith(first, second)
        compose.runOnIdle { model.fetchModuleList() }
        dispatcher.next().run()
        compose.waitUntil(10_000) { !model.uiState.value.isRefreshing }

        val changedFirst = first.copy(enabled = false)
        repo.replyWith(second, changedFirst)
        compose.runOnIdle { model.fetchModuleList(resort = false) }
        val projection = dispatcher.next()
        model.uiState.value.let { state ->
            assertEquals(listOf(first, second), state.modules)
            assertEquals(listOf(first, second), state.moduleList)
            assertTrue(state.isRefreshing)
        }
        projection.run()
        compose.waitUntil(10_000) { !model.uiState.value.isRefreshing }
        model.uiState.value.let { state ->
            assertEquals(listOf(second, changedFirst), state.modules)
            assertEquals(listOf(changedFirst, second), state.moduleList)
        }

        compose.runOnIdle { model.updateSearchText("installed") }
        dispatcher.next().run()
        compose.waitUntil(10_000) { model.uiState.value.searchResults == listOf(second, changedFirst) }

        repo.replyWith(first, second)
        compose.runOnIdle { model.fetchModuleList(resort = false) }
        dispatcher.next().run()
        compose.waitUntil(10_000) { !model.uiState.value.isRefreshing }
        assertEquals(listOf(second, first), model.uiState.value.searchResults)
    }

    @Test
    fun refreshCannotPublishSearchResultsForAClearedQuery() {
        val repo = ScriptedModules()
        val dispatcher = QueuedListDispatcher()
        val model = newOwner(repo, dispatcher).model
        repo.replyWith(installedModule)
        compose.runOnIdle { model.fetchModuleList() }
        dispatcher.next().run()
        compose.waitUntil(10_000) { !model.uiState.value.isRefreshing }

        compose.runOnIdle { model.updateSearchText("restoration_test") }
        dispatcher.next().run()
        compose.waitUntil(10_000) { model.uiState.value.searchResults == listOf(installedModule) }

        val refreshed = installedModule.copy(enabled = false)
        repo.replyWith(refreshed)
        compose.runOnIdle { model.fetchModuleList() }
        val projection = dispatcher.next()
        compose.runOnIdle { model.updateSearchText("") }
        projection.run()
        compose.waitUntil(10_000) { !model.uiState.value.isRefreshing }
        model.uiState.value.let { state ->
            assertEquals(listOf(refreshed), state.moduleList)
            assertEquals(SearchStatus.ResultStatus.DEFAULT, state.searchStatus.resultStatus)
            assertTrue(state.searchResults.isEmpty())
        }
    }

    @Test
    fun refreshUpdatesRetainedSearchRowsWhileNewQueryIsPending() {
        val repo = ScriptedModules()
        val dispatcher = QueuedListDispatcher()
        val model = newOwner(repo, dispatcher).model
        val first = installedModule.copy(id = "common_alpha")
        val removed = installedModule.copy(id = "common_beta")
        val nextMatch = installedModule.copy(id = "gamma")
        repo.replyWith(first, removed, nextMatch)
        compose.runOnIdle { model.fetchModuleList() }
        dispatcher.next().run()
        compose.waitUntil(10_000) { !model.uiState.value.isRefreshing }

        compose.runOnIdle { model.updateSearchText("common") }
        dispatcher.next().run()
        compose.waitUntil(10_000) { model.uiState.value.searchResults == listOf(first, removed) }

        val changed = first.copy(enabled = false)
        repo.replyWith(changed, nextMatch)
        compose.runOnIdle { model.fetchModuleList(resort = false) }
        val projection = dispatcher.next()
        compose.runOnIdle {
            model.updateSearchText("gamma")
            assertEquals(listOf(first, removed), model.uiState.value.searchResults)
        }
        projection.run()

        val pendingSearch = dispatcher.next()
        assertEquals(listOf(changed), model.uiState.value.searchResults)
        assertEquals(SearchStatus.ResultStatus.SHOW, model.uiState.value.searchStatus.resultStatus)
        pendingSearch.run()
        compose.waitUntil(10_000) { model.uiState.value.searchResults == listOf(nextMatch) }
    }

    @Test
    fun staleReadAndFailedRetryLeaveRefreshPending() {
        val repo = ScriptedModules()
        val dispatcher = QueuedListDispatcher()
        val model = newOwner(repo, dispatcher).model
        repo.replyWith(installedModule)
        compose.runOnIdle { model.fetchModuleList() }
        val oldProjection = dispatcher.next()
        compose.runOnIdle { model.markNeedRefresh() }
        oldProjection.run()
        compose.waitUntil(10_000) { !model.uiState.value.isRefreshing }
        compose.runOnIdle { assertTrue(model.isNeedRefresh) }

        compose.runOnIdle { model.refreshOnResume() }
        compose.waitUntil(10_000) { repo.requests.get() == 2 }
        repo.failRead()
        compose.waitUntil(10_000) { !model.uiState.value.isRefreshing }
        assertEquals(listOf(installedModule), model.uiState.value.moduleList)
        assertTrue(model.uiState.value.hasLoaded)
        compose.runOnIdle { assertTrue(model.isNeedRefresh) }

        val refreshed = installedModule.copy(enabled = false)
        repo.replyWith(refreshed)
        compose.runOnIdle { model.refreshOnResume() }
        dispatcher.next().run()
        compose.waitUntil(10_000) { !model.uiState.value.isRefreshing }
        compose.runOnIdle { assertFalse(model.isNeedRefresh) }
        assertEquals(listOf(refreshed), model.uiState.value.moduleList)
    }

    @Test
    fun resumeReplacesInFlightReadWhenRefreshIsPending() {
        val repo = ScriptedModules()
        val dispatcher = QueuedListDispatcher()
        val model = newOwner(repo, dispatcher).model
        repo.replyWith(installedModule)
        compose.runOnIdle { model.fetchModuleList() }
        val oldProjection = dispatcher.next()

        val refreshed = installedModule.copy(enabled = false)
        repo.replyWith(refreshed)
        compose.runOnIdle {
            model.markNeedRefresh()
            model.refreshOnResume()
        }
        oldProjection.run()
        val replacement = dispatcher.next()
        assertTrue(model.uiState.value.isRefreshing)
        assertFalse(model.uiState.value.hasLoaded)
        replacement.run()
        compose.waitUntil(10_000) { !model.uiState.value.isRefreshing }
        compose.runOnIdle { assertFalse(model.isNeedRefresh) }
        assertEquals(listOf(refreshed), model.uiState.value.moduleList)
    }

    @Test
    fun uninstallConfirmationCancelsEarlierUpdateChangelog() {
        val model = newOwner().model
        val other = installedModule.copy(id = "other_module")
        ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
            server.soTimeout = 5_000
            val updateInfo = ModuleUpdateInfo(
                "https://example.com/module.zip",
                "2",
                "http://127.0.0.1:${server.localPort}/changelog",
            )
            compose.runOnIdle {
                model.viewModelScope.launch { model.requestUpdateConfirmation(installedModule, updateInfo) }
            }
            server.acceptUpdateRequest().use { changelog ->
                changelog.sendUpdateResponse(body = "", contentLength = 128)
                compose.runOnIdle { model.requestUninstallConfirmation(other) }
                assertEquals(-1, changelog.getInputStream().read())
            }
            assertEquals(ModuleConfirmRequest.Uninstall(other), model.uiState.value.confirmDialogState?.request)
        }
    }

    @Test
    fun replacementCancelsOldRequestAndQueuedCheckGetsItsOwnTimeout() {
        val realRepo = ModuleRepositoryImpl()
        val repo = ScriptedModules(realRepo::checkUpdate)
        val model = newOwner(repo, checkModuleUpdates = true).model
        val zipUrl = "https://example.com/current.zip"
        ServerSocket(0, 6, InetAddress.getByName("127.0.0.1")).use { server ->
            server.soTimeout = 7_000
            val module = installedModule.copy(updateJson = "http://127.0.0.1:${server.localPort}/update.json")
            val otherModules = List(5) { module.copy(id = "${module.id}_$it") }
            withBusyDocumentDispatcher {
                repo.replyWith(module)
                compose.runOnIdle { model.fetchModuleList() }
                server.acceptUpdateRequest().use { first ->
                    first.soTimeout = 3_000
                    first.sendUpdateResponse(body = "", contentLength = 128)
                    repo.replyWith(module, *otherModules.toTypedArray())
                    compose.runOnIdle { model.fetchModuleList(updateCheck = ModuleViewModel.UpdateCheck.Force) }
                    assertEquals(-1, first.getInputStream().read())
                }
            }

            val stalled = mutableListOf<Socket>()
            try {
                // Fill the host's five concurrent slots with stalled response bodies.
                repeat(5) {
                    val socket = server.acceptUpdateRequest().also(stalled::add)
                    socket.sendUpdateResponse(body = "", contentLength = 128)
                }
                stalled.forEach { assertEquals(-1, it.getInputStream().read()) }
            } finally {
                stalled.forEach { it.close() }
            }

            server.acceptUpdateRequest().use { queued ->
                queued.soTimeout = 750
                assertThrows(SocketTimeoutException::class.java) { queued.getInputStream().read() }
                queued.sendUpdateResponse("""{"version":"3","versionCode":3,"zipUrl":"$zipUrl"}""")
            }
            compose.waitUntil(5_000) { !model.uiState.value.isRefreshing }
            assertEquals(listOf(zipUrl), model.uiState.value.updateInfo.values.map { it.downloadUrl })
        }
    }

    private fun withBusyDocumentDispatcher(block: () -> Unit) {
        ServerSocket(0, 5, InetAddress.getByName("127.0.0.1")).use { server ->
            server.soTimeout = 7_000
            val request = Request.Builder().url("http://127.0.0.1:${server.localPort}/document").build()
            val calls = List(5) { ksuApp.okhttpClient.newCall(request) }
            val callback = object : Callback {
                override fun onFailure(call: Call, e: IOException) = Unit
                override fun onResponse(call: Call, response: Response) = response.close()
            }
            val sockets = mutableListOf<Socket>()
            try {
                calls.forEach { it.enqueue(callback) }
                repeat(calls.size) { sockets += server.acceptUpdateRequest() }
                block()
            } finally {
                calls.forEach { it.cancel() }
                sockets.forEach { it.close() }
            }
        }
    }

    private fun ServerSocket.acceptUpdateRequest(): Socket = accept().apply {
        soTimeout = 7_000
        val reader = getInputStream().bufferedReader()
        while (!reader.readLine().isNullOrEmpty()) {
            // Consume the request headers before sending the response.
        }
    }

    private fun Socket.sendUpdateResponse(body: String, contentLength: Int = body.length) {
        val headers = "HTTP/1.1 200 OK\r\nContent-Length: $contentLength\r\nConnection: close\r\n\r\n"
        getOutputStream().write((headers + body).toByteArray())
    }

    @Test
    fun automaticChecksCoolDownAfterFailureAndManualRefreshBypassesCache() {
        val oldCheckStarted = AtomicInteger()
        val newChecks = AtomicInteger()
        var now = 0L
        val oldResult = CompletableDeferred<ModuleUpdateInfo>()
        val module = installedModule.copy(updateJson = "https://example.com/update.json")
        val refreshed = module.copy(version = "2.0", versionCode = 2)
        val staleUpdate = ModuleUpdateInfo("https://example.com/old.zip", "2", "", versionCode = 2)
        val currentUpdate = ModuleUpdateInfo("https://example.com/current.zip", "3", "", versionCode = 3)
        val repo = ScriptedModules { checked ->
            if (checked.versionCode == module.versionCode) {
                oldCheckStarted.incrementAndGet()
                Result.success(withContext(NonCancellable) { oldResult.await() })
            } else {
                when (newChecks.incrementAndGet()) {
                    1, 2 -> Result.failure(IOException("offline"))
                    3 -> Result.success(ModuleUpdateInfo.Empty)
                    else -> Result.success(currentUpdate)
                }
            }
        }
        val model = newOwner(repo, checkModuleUpdates = true, elapsedRealtime = { now }).model
        try {
            repo.replyWith(module)
            compose.runOnIdle { model.fetchModuleList(updateCheck = ModuleViewModel.UpdateCheck.Skip) }
            compose.waitUntil(5_000) { !model.uiState.value.isRefreshing }
            assertEquals(0, oldCheckStarted.get())

            repo.replyWith(module)
            compose.runOnIdle { model.fetchModuleList() }
            compose.waitUntil(5_000) { oldCheckStarted.get() == 1 && !model.uiState.value.isRefreshing }

            repo.replyWith(refreshed)
            compose.runOnIdle { model.refreshOnResume() }
            compose.waitUntil(5_000) { newChecks.get() == 1 && !model.uiState.value.isRefreshing }
            compose.runOnIdle { assertFalse(module.id in model.uiState.value.updateInfo) }

            repo.replyWith(refreshed)
            compose.runOnIdle { model.fetchModuleList(updateCheck = ModuleViewModel.UpdateCheck.Await) }
            compose.waitUntil(5_000) { !model.uiState.value.isRefreshing }
            assertEquals(1, newChecks.get())

            compose.runOnIdle { now += 60_000L }
            repo.replyWith(refreshed)
            compose.runOnIdle { model.fetchModuleList(updateCheck = ModuleViewModel.UpdateCheck.Await) }
            compose.waitUntil(5_000) { !model.uiState.value.isRefreshing }
            assertEquals(2, newChecks.get())

            repo.replyWith(refreshed)
            compose.runOnIdle { model.fetchModuleList(updateCheck = ModuleViewModel.UpdateCheck.Force) }
            compose.waitUntil(5_000) { !model.uiState.value.isRefreshing }
            assertEquals(ModuleUpdateInfo.Empty, model.uiState.value.updateInfo[module.id])

            repo.replyWith(refreshed)
            compose.runOnIdle { model.fetchModuleList(updateCheck = ModuleViewModel.UpdateCheck.Force) }
            compose.waitUntil(5_000) { !model.uiState.value.isRefreshing }
            assertEquals(currentUpdate, model.uiState.value.updateInfo[module.id])
            compose.runOnIdle { oldResult.complete(staleUpdate) }
            compose.runOnIdle { assertEquals(currentUpdate, model.uiState.value.updateInfo[module.id]) }
        } finally {
            oldResult.complete(staleUpdate)
        }
    }

    private fun newOwner(
        repo: ModuleRepository = InstalledModules(),
        listDispatcher: CoroutineDispatcher = Dispatchers.Default,
        checkModuleUpdates: Boolean = false,
        sortEnabledFirst: Boolean = false,
        elapsedRealtime: () -> Long = SystemClock::elapsedRealtime,
    ) = ModuleOwner(repo, listDispatcher, checkModuleUpdates, sortEnabledFirst, elapsedRealtime).also { owners += it }

    @androidx.compose.runtime.Composable
    private fun TestPage(owner: ModuleOwner, permissions: PermissionRequests, active: Boolean) {
        CompositionLocalProvider(
            LocalActivityResultRegistryOwner provides permissions,
            LocalViewModelStoreOwner provides owner,
            LocalUiMode provides UiMode.Material,
            LocalNavigator provides rememberNavigator(Route.Main),
        ) {
            KernelSUTheme(ThemeController.getAppSettings(), UiMode.Material) {
                ModulePager(bottomInnerPadding = 0.dp, isCurrentPage = active)
            }
        }
    }

    @Test
    fun inactivePageReloadsAfterProcessDeathWithoutRepeatingPermission() {
        val restoration = StateRestorationTester(compose)
        val permissions = PermissionRequests()
        val expectedPermissionRequests = if (Build.VERSION.SDK_INT >= 33) 1 else 0
        val isCurrentPage = mutableStateOf(true)
        var owner = newOwner()
        restoration.setContent {
            TestPage(owner, permissions, isCurrentPage.value)
        }
        compose.waitUntil(10_000) { owner.model.uiState.value.moduleList.size == 1 }
        assertEquals(expectedPermissionRequests, permissions.requests)
        compose.runOnIdle { isCurrentPage.value = false }
        compose.waitForIdle()

        // Restore the saved page state with a fresh ViewModel.
        compose.runOnIdle {
            owner.viewModelStore.clear()
            owner = newOwner()
        }
        restoration.emulateSavedInstanceStateRestore()
        compose.runOnIdle { isCurrentPage.value = true }
        compose.waitForIdle()
        assertEquals("Restoration must not repeat a denied notification permission request", expectedPermissionRequests, permissions.requests)
        compose.waitUntil(10_000) { owner.model.uiState.value.moduleList.size == 1 }
        assertEquals(listOf(installedModule), owner.model.uiState.value.moduleList)
    }

    private class PermissionRequests : ActivityResultRegistryOwner {
        var requests = 0
        override val activityResultRegistry = object : ActivityResultRegistry() {
            override fun <I, O> onLaunch(
                requestCode: Int,
                contract: ActivityResultContract<I, O>,
                input: I,
                options: ActivityOptionsCompat?,
            ) {
                check(contract is ActivityResultContracts.RequestPermission)
                requests++
                dispatchResult(requestCode, false)
            }
        }
    }

    private class ModuleOwner(
        repo: ModuleRepository,
        listDispatcher: CoroutineDispatcher,
        checkModuleUpdates: Boolean,
        sortEnabledFirst: Boolean,
        elapsedRealtime: () -> Long,
    ) : ViewModelStoreOwner {
        override val viewModelStore = ViewModelStore()
        val model = ViewModelProvider(this, object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <T : ViewModel> create(modelClass: Class<T>): T = ModuleViewModel(
                repo = repo,
                settingsRepo = object : SettingsRepository by SettingsRepositoryImpl() {
                    override var checkModuleUpdate = checkModuleUpdates
                    override var moduleSortActionFirst = false
                    override var moduleSortEnabledFirst = sortEnabledFirst
                },
                listDispatcher = listDispatcher,
                elapsedRealtime = elapsedRealtime,
            ) as T
        })[ModuleViewModel::class.java]
    }

    private class QueuedListDispatcher : CoroutineDispatcher() {
        private val tasks = LinkedBlockingQueue<Runnable>()

        override fun dispatch(context: CoroutineContext, block: Runnable) {
            tasks.add(block)
        }

        fun next(): Runnable = checkNotNull(tasks.poll(10, TimeUnit.SECONDS)) { "Module list computation did not start" }
    }

    private class ScriptedModules(
        private val moduleUpdate: suspend (Module) -> Result<ModuleUpdateInfo> = { Result.success(ModuleUpdateInfo.Empty) },
    ) : ModuleRepository {
        val requests = AtomicInteger()
        private val results = Channel<Result<List<Module>>>(Channel.UNLIMITED)

        fun replyWith(vararg modules: Module) {
            results.trySend(Result.success(modules.asList())).getOrThrow()
        }

        fun failRead() {
            results.trySend(Result.failure(IllegalStateException("read failed"))).getOrThrow()
        }

        override suspend fun getModules(): Result<List<Module>> {
            requests.incrementAndGet()
            return results.receive()
        }
        override suspend fun checkUpdate(module: Module) = moduleUpdate(module)
    }

    private class InstalledModules : ModuleRepository {
        override suspend fun getModules() = Result.success(listOf(installedModule))
        override suspend fun checkUpdate(module: Module) = Result.success(ModuleUpdateInfo.Empty)
    }

    companion object {
        private val installedModule = Module(
            id = "restoration_test", name = "Installed test module", author = "Test",
            version = "1.0", versionCode = 1, description = "Installed before process death",
            enabled = true, update = false, remove = false, updateJson = "",
            hasWebUi = false, hasActionScript = false, metamodule = false,
            actionIconPath = null, webUiIconPath = null,
        )
    }
}
