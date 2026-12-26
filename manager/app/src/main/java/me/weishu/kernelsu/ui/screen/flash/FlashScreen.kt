package me.weishu.kernelsu.ui.screen.flash

import android.widget.Toast
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.dropUnlessResumed
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import me.weishu.kernelsu.Natives
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.navigation3.LocalNavigator
import me.weishu.kernelsu.ui.util.RebootSuggestion
import me.weishu.kernelsu.ui.util.reboot

@Composable
fun FlashScreen(
    flashIt: FlashIt,
    onBackEnabledChange: (Boolean) -> Unit,
    onModuleFlashFinished: () -> Unit,
) {
    val navigator = LocalNavigator.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var text by rememberSaveable { mutableStateOf("") }
    val logContent = remember { StringBuilder() }
    var rebootSuggestion by rememberSaveable { mutableStateOf(RebootSuggestion.NONE) }
    var flashingStatus by rememberSaveable { mutableStateOf(FlashingStatus.FLASHING) }
    var actionInProgress by rememberSaveable { mutableStateOf(false) }
    val needJailbreakWarning = flashIt is FlashIt.FlashBoot && Natives.isLateLoadMode
    val requiresRebootChoice = flashIt is FlashIt.FlashModules &&
        rebootSuggestion == RebootSuggestion.HARD && Natives.isLateLoadMode
    var showRebootOptions by rememberSaveable { mutableStateOf(false) }
    var flashingEnabled by rememberSaveable { mutableStateOf(!needJailbreakWarning) }
    var warningDismissed by remember { mutableStateOf(false) }
    val uiMode = LocalUiMode.current
    val snackbarHost = remember { SnackbarHostState() }
    val backEnabled = flashingStatus != FlashingStatus.FLASHING

    fun isWarningPending() = needJailbreakWarning && !flashingEnabled && !warningDismissed

    SideEffect { onBackEnabledChange(backEnabled && !showRebootOptions) }
    NavigationBackHandler(
        state = rememberNavigationEventState(NavigationEventInfo.None),
        isBackEnabled = !backEnabled,
        onBackCompleted = {},
    )

    fun showMessage(message: String) {
        scope.launch {
            if (uiMode == UiMode.Material) {
                snackbarHost.showSnackbar(message)
            } else {
                Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
            }
        }
    }

    fun startReboot(suggestion: RebootSuggestion) {
        val reason = when (suggestion) {
            RebootSuggestion.NONE -> return
            RebootSuggestion.SOFT -> "soft_reboot"
            RebootSuggestion.HARD -> ""
        }
        if (actionInProgress) return
        actionInProgress = true
        scope.launch {
            withContext(Dispatchers.IO) { reboot(reason) }
        }
    }

    FlashEffect(
        flashIt = flashIt,
        text = text,
        logContent = logContent,
        onTextUpdate = { text = it },
        onRebootSuggestionChange = { rebootSuggestion = it },
        onFlashingStatusChange = { status ->
            flashingStatus = status
            if (flashIt is FlashIt.FlashModules) onModuleFlashFinished()
        },
        enabled = flashingEnabled,
    )

    val state = FlashUiState(
        text = text,
        showRebootAction = rebootSuggestion != RebootSuggestion.NONE,
        flashingStatus = flashingStatus,
        showJailbreakWarning = isWarningPending(),
        rebootLabelRes = when {
            requiresRebootChoice -> R.string.reboot_options
            rebootSuggestion == RebootSuggestion.SOFT -> R.string.reboot_soft
            else -> R.string.reboot
        },
        actionInProgress = actionInProgress,
    )
    val actions = FlashScreenActions(
        onBack = dropUnlessResumed { if (backEnabled) navigator.pop() },
        onSaveLog = saveLog(logContent, scope) { showMessage(it) },
        onReboot = {
            if (requiresRebootChoice) {
                showRebootOptions = true
            } else {
                startReboot(rebootSuggestion)
            }
        },
        onClose = dropUnlessResumed { navigator.pop() },
        onConfirmJailbreakWarning = { if (isWarningPending()) flashingEnabled = true },
        onDismissJailbreakWarning = dropUnlessResumed {
            if (isWarningPending()) {
                warningDismissed = true
                navigator.pop()
            }
        },
    )

    when (uiMode) {
        UiMode.Miuix -> FlashScreenMiuix(state, actions)
        UiMode.Material -> FlashScreenMaterial(state, actions, snackbarHost)
    }

    JailbreakRebootDialog(
        show = showRebootOptions,
        onChoose = { suggestion ->
            if (showRebootOptions) {
                showRebootOptions = false
                startReboot(suggestion)
            }
        },
    )
}
