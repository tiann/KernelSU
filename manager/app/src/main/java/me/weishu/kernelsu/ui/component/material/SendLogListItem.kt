package me.weishu.kernelsu.ui.component.material

import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.net.Uri
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.BugReport
import androidx.compose.material.icons.filled.Save
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import androidx.lifecycle.lifecycleScope
import com.itos.coui.menu.CouiMenuItem
import com.itos.coui.menu.Menu
import com.itos.coui.menu.couiMenuAnchor
import com.itos.coui.menu.rememberCouiMenuAnchor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import me.weishu.kernelsu.BuildConfig
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle
import me.weishu.kernelsu.ui.component.dialog.rememberLoadingDialog
import me.weishu.kernelsu.ui.util.getBugreportFile
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import top.yukonga.miuix.kmp.nav.gesture.WindowNavigationEventBridge

private tailrec fun Context.findComponentActivity(): ComponentActivity? {
    return when (this) {
        is ComponentActivity -> this
        is ContextWrapper -> baseContext.findComponentActivity()
        else -> null
    }
}

@Composable
internal fun SendLogListItem(snackbarHostState: SnackbarHostState) {
    var expanded by remember { mutableStateOf(false) }
    val coui = LocalUiStyle.current == UiStyle.Coui
    val context = LocalContext.current
    val activity = context.findComponentActivity()
    val logSaved = stringResource(R.string.log_saved)
    val saveLog = stringResource(R.string.save_log)
    val sendLog = stringResource(R.string.send_log)
    val loadingDialog = rememberLoadingDialog()
    val haptic = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()

    val exportBugreportLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/gzip")
    ) { uri: Uri? ->
        if (uri == null) {
            if (!coui) expanded = false
            return@rememberLauncherForActivityResult
        }
        val lifecycleScope = activity?.lifecycleScope ?: scope
        lifecycleScope.launch {
            loadingDialog.show()
            try {
                withContext(Dispatchers.IO) {
                    context.contentResolver.openOutputStream(uri)?.use { output ->
                        getBugreportFile(context).inputStream().use {
                            it.copyTo(output)
                        }
                    }
                }
            } finally {
                loadingDialog.hide()
            }
            if (!coui) expanded = false
            snackbarHostState.currentSnackbarData?.dismiss()
            snackbarHostState.showSnackbar(logSaved)
        }
    }
    val save: () -> Unit = {
        haptic.performHapticFeedback(HapticFeedbackType.VirtualKey)
        val formatter = DateTimeFormatter.ofPattern("yyyy-MM-dd_HH_mm")
        val current = LocalDateTime.now().format(formatter)
        exportBugreportLauncher.launch("KernelSU_bugreport_${current}.tar.gz")
    }
    val share: () -> Unit = {
        haptic.performHapticFeedback(HapticFeedbackType.VirtualKey)
        scope.launch {
            val bugreport = loadingDialog.withLoading {
                withContext(Dispatchers.IO) {
                    getBugreportFile(context)
                }
            }

            val uri: Uri = FileProvider.getUriForFile(
                context, "${BuildConfig.APPLICATION_ID}.fileprovider", bugreport
            )

            val shareIntent = Intent(Intent.ACTION_SEND).apply {
                putExtra(Intent.EXTRA_STREAM, uri)
                setDataAndType(uri, "application/gzip")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }

            context.startActivity(Intent.createChooser(shareIntent, sendLog))
        }
    }

    if (coui) {
        val anchor = rememberCouiMenuAnchor()
        Box {
            CouiListItem(
                modifier = Modifier.couiMenuAnchor(anchor),
                onClick = { anchor.open { expanded = true } },
                hoverLocked = expanded,
                headlineContent = { Text(sendLog) },
                leadingContent = {
                    Icon(painterResource(R.drawable.manager_coui_settings_send_log), contentDescription = null)
                },
                trailingContent = { CouiPopupIcon() },
            )
            Menu(
                anchor = anchor,
                expanded = expanded,
                onDismissRequest = { expanded = false },
                items = listOf(
                    CouiMenuItem(save, saveLog, icon = Icons.Filled.Save),
                    CouiMenuItem(share, sendLog, icon = Icons.Filled.Share),
                ),
                onItemClick = {
                    expanded = false
                    it.value()
                },
            )
        }
        return
    }

    SegmentedListItem(
        onClick = { expanded = true },
        headlineContent = { Text(sendLog) },
        leadingContent = { Icon(Icons.Filled.BugReport, contentDescription = null) },
    )
    if (!expanded) return

    ModalBottomSheet(
        onDismissRequest = { expanded = false },
        shape = expressiveBottomSheetShape(),
        containerColor = MaterialTheme.colorScheme.surfaceContainer,
        content = {
            WindowNavigationEventBridge()
            Row(
                modifier = Modifier
                    .padding(top = 16.dp, bottom = 32.dp)
                    .align(Alignment.CenterHorizontally)
            ) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    FilledTonalIconButton(
                        modifier = Modifier.size(64.dp),
                        onClick = save,
                    ) {
                        Icon(
                            Icons.Filled.Save,
                            contentDescription = saveLog,
                            modifier = Modifier.align(Alignment.CenterHorizontally)
                        )
                    }
                    Spacer(modifier = Modifier.height(8.dp))
                    Text(
                        text = saveLog, textAlign = TextAlign.Center.also {
                            LineHeightStyle(
                                alignment = LineHeightStyle.Alignment.Center, trim = LineHeightStyle.Trim.None
                            )
                        }
                    )
                }
                Spacer(Modifier.width(16.dp))
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    FilledTonalIconButton(
                        modifier = Modifier.size(64.dp),
                        onClick = share,
                    ) {
                        Icon(
                            Icons.Filled.Share,
                            contentDescription = sendLog,
                            modifier = Modifier.align(Alignment.CenterHorizontally)
                        )
                    }
                    Spacer(modifier = Modifier.height(8.dp))
                    Text(
                        text = sendLog, textAlign = TextAlign.Center.also {
                            LineHeightStyle(
                                alignment = LineHeightStyle.Alignment.Center, trim = LineHeightStyle.Trim.None
                            )
                        })
                }
            }
        })
}
