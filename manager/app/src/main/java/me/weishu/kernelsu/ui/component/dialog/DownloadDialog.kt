package me.weishu.kernelsu.ui.component.dialog

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.component.material.ExpressiveDialog
import me.weishu.kernelsu.ui.component.moveFocusOnTab
import top.yukonga.miuix.kmp.glass.GlassDialogButton
import top.yukonga.miuix.kmp.glass.GlassDialogButtonRole
import top.yukonga.miuix.kmp.glass.GlassTextField
import top.yukonga.miuix.kmp.theme.MiuixTheme

@Composable
fun DownloadDialog(
    show: Boolean,
    onConfirm: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    when (LocalUiMode.current) {
        UiMode.Miuix -> DownloadDialogMiuix(show, onConfirm, onDismiss)
        UiMode.Material -> DownloadDialogMaterial(show, onConfirm, onDismiss)
    }
}

@Composable
private fun DownloadDialogMaterial(
    show: Boolean,
    onConfirm: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    if (!show) return

    var url by remember { mutableStateOf("") }
    ExpressiveDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.download_dialog_title)) },
        text = {
            OutlinedTextField(
                value = url,
                onValueChange = { url = it },
                placeholder = { Text(stringResource(R.string.download_dialog_msg)) },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                modifier = Modifier.fillMaxWidth()
            )
        },
        confirmButton = {
            TextButton(
                enabled = isValidUrl(url.trim()),
                onClick = { onConfirm(url.trim()) }
            ) {
                Text(stringResource(android.R.string.ok))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(android.R.string.cancel))
            }
        }
    )
}

@Composable
private fun DownloadDialogMiuix(
    show: Boolean,
    onConfirm: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val url = remember { TextFieldState() }
    val validUrl = isValidUrl(url.text.toString().trim())
    val urlFocus = remember { FocusRequester() }
    val cancelFocus = remember { FocusRequester() }
    val confirmFocus = remember { FocusRequester() }
    var acceptingActions by remember(show) { mutableStateOf(show) }
    val finish: (() -> Unit) -> Unit = { action ->
        if (acceptingActions) {
            acceptingActions = false
            action()
        }
    }
    val dismiss = { finish(onDismiss) }
    ModalGlassDialog(
        initialFocus = cancelFocus,
        firstFocus = urlFocus,
        lastFocus = if (validUrl) confirmFocus else cancelFocus,
        show = show,
        title = stringResource(R.string.download_dialog_title),
        onDismissRequest = dismiss,
        content = {
            Column(modifier = Modifier.fillMaxWidth()) {
                GlassTextField(
                    state = url,
                    label = stringResource(R.string.download_dialog_msg),
                    modifier = Modifier.fillMaxWidth().focusRequester(urlFocus).moveFocusOnTab(),
                    lineLimits = TextFieldLineLimits.SingleLine,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    readOnly = !show || !acceptingActions,
                )
                Row(
                    horizontalArrangement = Arrangement.SpaceBetween,
                    modifier = Modifier.padding(top = 12.dp)
                ) {
                    GlassDialogButton(
                        onClick = dismiss,
                        modifier = Modifier.weight(1f).dialogActionFocus(cancelFocus),
                    ) {
                        Text(stringResource(android.R.string.cancel), style = MiuixTheme.textStyles.button)
                    }
                    Spacer(Modifier.width(20.dp))
                    GlassDialogButton(
                        enabled = validUrl,
                        onClick = {
                            val enteredUrl = url.text.toString().trim()
                            if (isValidUrl(enteredUrl)) finish { onConfirm(enteredUrl) }
                        },
                        modifier = Modifier.weight(1f).dialogActionFocus(confirmFocus, enabled = validUrl),
                        role = GlassDialogButtonRole.Primary,
                    ) {
                        Text(stringResource(android.R.string.ok), style = MiuixTheme.textStyles.button)
                    }
                }
            }
        }
    )
}

private fun isValidUrl(url: String): Boolean {
    if (url.isEmpty()) return false
    val uri = url.toUri()
    return uri.scheme.equals("https", ignoreCase = true) &&
        !uri.host.isNullOrEmpty() &&
        !uri.path.isNullOrEmpty()
}
