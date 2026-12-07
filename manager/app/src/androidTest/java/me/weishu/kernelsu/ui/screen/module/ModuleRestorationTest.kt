package me.weishu.kernelsu.ui.screen.module

import android.os.Build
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
import androidx.lifecycle.viewmodel.compose.LocalViewModelStoreOwner
import me.weishu.kernelsu.data.model.Module
import me.weishu.kernelsu.data.model.ModuleUpdateInfo
import me.weishu.kernelsu.data.repository.ModuleRepository
import me.weishu.kernelsu.data.repository.SettingsRepository
import me.weishu.kernelsu.data.repository.SettingsRepositoryImpl
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.navigation3.LocalNavigator
import me.weishu.kernelsu.ui.navigation3.Route
import me.weishu.kernelsu.ui.navigation3.rememberNavigator
import me.weishu.kernelsu.ui.theme.KernelSUTheme
import me.weishu.kernelsu.ui.theme.ThemeController
import me.weishu.kernelsu.ui.viewmodel.ModuleViewModel
import kotlinx.coroutines.channels.Channel
import java.util.concurrent.atomic.AtomicInteger
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.Assert.assertEquals

class ModuleRestorationTest {
    @get:Rule
    val compose = createComposeRule()

    private val owners = mutableListOf<ModuleOwner>()

    @After
    fun clearViewModels() {
        compose.runOnIdle { owners.forEach { it.viewModelStore.clear() } }
    }

    @Test
    fun failedInitialLoadRemainsUnloaded() {
        val repo = ScriptedModules()
        val owner = newOwner(repo)
        compose.runOnIdle { owner.model.fetchModuleList() }
        compose.waitUntil(10_000) { repo.requests.get() == 1 }
        repo.results.trySend(Result.failure(IllegalStateException("read failed"))).getOrThrow()
        compose.waitUntil(10_000) { !owner.model.uiState.value.isRefreshing }
        assertFalse(owner.model.uiState.value.hasLoaded)
    }

    @Test
    fun pageReactivationRetriesFailedLoadWithoutRepeatingPermission() {
        val repo = ScriptedModules()
        val owner = newOwner(repo)
        val permissions = PermissionRequests()
        val active = mutableStateOf(true)
        compose.setContent { TestPage(owner, permissions, active.value) }
        compose.waitUntil(10_000) { repo.requests.get() == 1 }
        repo.results.trySend(Result.failure(IllegalStateException("read failed"))).getOrThrow()
        compose.waitUntil(10_000) { !owner.model.uiState.value.isRefreshing }
        compose.runOnIdle { active.value = false }
        compose.waitForIdle()
        compose.runOnIdle { active.value = true }
        compose.waitUntil(10_000) { repo.requests.get() == 2 }
        repo.results.trySend(Result.success(listOf(installedModule))).getOrThrow()
        compose.waitUntil(10_000) { owner.model.uiState.value.moduleList.size == 1 }
        assertTrue(owner.model.uiState.value.hasLoaded)
        assertEquals(if (Build.VERSION.SDK_INT >= 33) 1 else 0, permissions.requests)
    }

    @Test
    fun failedRefreshKeepsPreviouslyLoadedModules() {
        val repo = ScriptedModules()
        val owner = newOwner(repo)
        repo.results.trySend(Result.success(listOf(installedModule))).getOrThrow()
        compose.runOnIdle { owner.model.fetchModuleList() }
        compose.waitUntil(10_000) { !owner.model.uiState.value.isRefreshing && owner.model.uiState.value.moduleList.size == 1 }
        compose.runOnIdle {
            owner.model.markNeedRefresh()
            owner.model.fetchModuleList()
        }
        compose.waitUntil(10_000) { repo.requests.get() == 2 }
        repo.results.trySend(Result.failure(IllegalStateException("read failed"))).getOrThrow()
        compose.waitUntil(10_000) { !owner.model.uiState.value.isRefreshing }
        assertEquals(listOf("restoration_test"), owner.model.uiState.value.modules.map { it.id })
        assertEquals("restoration_test", owner.model.uiState.value.moduleList.single().id)
        assertTrue(owner.model.uiState.value.hasLoaded)
        assertTrue(owner.model.isNeedRefresh)
    }

    @Test
    fun successfulEmptyListIsLoadedAndNotRetriedOnTabSwitch() {
        val repo = ScriptedModules()
        val owner = newOwner(repo)
        val active = mutableStateOf(true)
        val permissions = PermissionRequests()
        compose.setContent { TestPage(owner, permissions, active.value) }
        compose.waitUntil(10_000) { repo.requests.get() == 1 }
        repo.results.trySend(Result.success(emptyList())).getOrThrow()
        compose.waitUntil(10_000) { !owner.model.uiState.value.isRefreshing }
        assertTrue(owner.model.uiState.value.hasLoaded)
        compose.runOnIdle { active.value = false }
        compose.waitForIdle()
        compose.runOnIdle { active.value = true }
        compose.waitForIdle()
        assertEquals(1, repo.requests.get())
        assertFalse(owner.model.uiState.value.isRefreshing)
        assertTrue(owner.model.uiState.value.modules.isEmpty())
    }

    @Test
    fun cancelledReadCannotCompleteReplacementLoad() {
        val repo = ScriptedModules()
        val owner = newOwner(repo)
        compose.runOnIdle { owner.model.fetchModuleList() }
        compose.waitUntil(10_000) { repo.requests.get() == 1 }
        compose.runOnIdle { owner.model.fetchModuleList() }
        compose.waitUntil(10_000) { repo.requests.get() == 2 }
        compose.waitForIdle()
        assertTrue(owner.model.uiState.value.isRefreshing)
        assertFalse(owner.model.uiState.value.hasLoaded)
        repo.results.trySend(Result.success(listOf(installedModule))).getOrThrow()
        compose.waitUntil(10_000) { !owner.model.uiState.value.isRefreshing && owner.model.uiState.value.moduleList.size == 1 }
        assertTrue(owner.model.uiState.value.hasLoaded)
    }

    private fun newOwner(repo: ModuleRepository = InstalledModules()) = ModuleOwner(repo).also { owners += it }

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
    fun inactivePageReloadsAfterProcessDeath() = restorePage(replaceViewModel = true)

    @Test
    fun inactivePageRetainsModulesAfterConfigurationChange() = restorePage(replaceViewModel = false)

    @Test
    fun activePageReloadsAfterProcessDeath() = restorePage(replaceViewModel = true, activeAtRestore = true)

    private fun restorePage(replaceViewModel: Boolean, activeAtRestore: Boolean = false) {
        val restoration = StateRestorationTester(compose)
        val permissions = PermissionRequests()
        val expectedPermissionRequests = if (Build.VERSION.SDK_INT >= 33) 1 else 0
        val isCurrentPage = mutableStateOf(true)
        var owner = newOwner()
        restoration.setContent {
            TestPage(owner, permissions, isCurrentPage.value)
        }
        compose.waitUntil(10_000) { owner.model.uiState.value.moduleList.size == 1 }
        assertEquals("restoration_test", owner.model.uiState.value.moduleList.single().id)
        assertEquals(expectedPermissionRequests, permissions.requests)
        compose.runOnIdle { isCurrentPage.value = activeAtRestore }
        compose.waitForIdle()

        // Saveable UI state survives process death; the ViewModel and its data do not.
        // Replace the owner without recomposing before the restoration tester saves state.
        if (replaceViewModel) {
            compose.runOnIdle {
                owner.viewModelStore.clear()
                owner = newOwner()
            }
        }
        restoration.emulateSavedInstanceStateRestore()
        compose.runOnIdle { isCurrentPage.value = true }
        compose.waitForIdle()
        assertEquals("Restoration must not repeat a denied notification permission request", expectedPermissionRequests, permissions.requests)
        compose.waitUntil(10_000) { owner.model.uiState.value.moduleList.size == 1 }
        assertEquals("restoration_test", owner.model.uiState.value.moduleList.single().id)
        compose.runOnIdle { owner.viewModelStore.clear() }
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

    private class ModuleOwner(repo: ModuleRepository) : ViewModelStoreOwner {
        override val viewModelStore = ViewModelStore()
        val model = ViewModelProvider(this, object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <T : ViewModel> create(modelClass: Class<T>): T = ModuleViewModel(
                repo = repo,
                settingsRepo = object : SettingsRepository by SettingsRepositoryImpl() {
                    override var checkModuleUpdate = false
                },
            ) as T
        })[ModuleViewModel::class.java]
    }

    private class ScriptedModules : ModuleRepository {
        val requests = AtomicInteger()
        val results = Channel<Result<List<Module>>>(Channel.UNLIMITED)
        override suspend fun getModules(): Result<List<Module>> {
            requests.incrementAndGet()
            return results.receive()
        }
        override suspend fun checkUpdate(module: Module) = Result.success(ModuleUpdateInfo.Empty)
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
