package me.weishu.kernelsu.ui.webui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.component.material.ExpressiveDialog
import me.weishu.kernelsu.webui.session.WebUIDialogRequest
import top.yukonga.miuix.kmp.basic.ButtonDefaults as MiuixButtonDefaults
import top.yukonga.miuix.kmp.basic.Text as MiuixText
import top.yukonga.miuix.kmp.basic.TextButton as MiuixTextButton
import top.yukonga.miuix.kmp.basic.TextField as MiuixTextField
import top.yukonga.miuix.kmp.window.WindowDialog

/** Renders the JS dialog request using the active design language. */
@Composable
fun WebUIDialog(dialog: WebUIDialogRequest?) {
    when (LocalUiMode.current) {
        UiMode.Miuix -> WebUIDialogMiuix(dialog)
        UiMode.Material -> WebUIDialogMaterial(dialog)
    }
}

@Composable
private fun WebUIDialogMiuix(dialog: WebUIDialogRequest?) {
    // Keep the dialog composed while it animates out: the request is retained after the session
    // clears it, and cleared again once WindowDialog reports the dismissal finished.
    var renderedDialog by remember { mutableStateOf<WebUIDialogRequest?>(null) }
    val latestDialog by rememberUpdatedState(dialog)
    SideEffect { if (dialog != null) renderedDialog = dialog }

    val show = dialog != null
    val current = dialog ?: renderedDialog ?: return

    when (current) {
        is WebUIDialogRequest.Alert -> {
            WindowDialog(
                show = show,
                modifier = Modifier.windowInsetsPadding(WindowInsets.systemBars.only(WindowInsetsSides.Top)),
                onDismissRequest = { current.dismiss() },
                onDismissFinished = { if (latestDialog == null) renderedDialog = null },
                content = {
                    Column {
                        Column(
                            modifier = Modifier
                                .weight(1f, fill = false)
                                .verticalScroll(rememberScrollState())
                        ) {
                            MiuixText(current.message)
                        }
                        Spacer(Modifier.height(12.dp))
                        MiuixTextButton(
                            modifier = Modifier.fillMaxWidth(),
                            onClick = { current.dismiss() },
                            text = stringResource(R.string.confirm),
                            colors = MiuixButtonDefaults.textButtonColorsPrimary()
                        )
                    }
                }
            )
        }

        is WebUIDialogRequest.Confirm -> {
            WindowDialog(
                show = show,
                modifier = Modifier.windowInsetsPadding(WindowInsets.systemBars.only(WindowInsetsSides.Top)),
                onDismissRequest = { current.cancel() },
                onDismissFinished = { if (latestDialog == null) renderedDialog = null },
                content = {
                    Column {
                        Column(
                            modifier = Modifier
                                .weight(1f, fill = false)
                                .verticalScroll(rememberScrollState())
                        ) {
                            MiuixText(current.message)
                        }
                        Spacer(Modifier.height(12.dp))
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            MiuixTextButton(
                                onClick = { current.cancel() },
                                text = stringResource(android.R.string.cancel),
                                modifier = Modifier.weight(1f),
                            )
                            Spacer(modifier = Modifier.width(20.dp))
                            MiuixTextButton(
                                onClick = { current.confirm() },
                                text = stringResource(R.string.confirm),
                                modifier = Modifier.weight(1f),
                                colors = MiuixButtonDefaults.textButtonColorsPrimary()
                            )
                        }
                    }
                }
            )
        }

        is WebUIDialogRequest.Prompt -> {
            val inputState = remember(current.id) { TextFieldState(current.defaultValue) }
            WindowDialog(
                show = show,
                modifier = Modifier.windowInsetsPadding(WindowInsets.systemBars.only(WindowInsetsSides.Top)),
                onDismissRequest = { current.cancel() },
                onDismissFinished = { if (latestDialog == null) renderedDialog = null },
                content = {
                    Column {
                        Column(
                            modifier = Modifier
                                .weight(1f, fill = false)
                                .verticalScroll(rememberScrollState())
                        ) {
                            MiuixText(current.message)
                        }
                        Spacer(Modifier.height(12.dp))
                        MiuixTextField(
                            modifier = Modifier.padding(bottom = 16.dp),
                            state = inputState
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            MiuixTextButton(
                                onClick = { current.cancel() },
                                text = stringResource(android.R.string.cancel),
                                modifier = Modifier.weight(1f),
                            )
                            Spacer(modifier = Modifier.width(20.dp))
                            MiuixTextButton(
                                onClick = { current.confirm(inputState.text.toString()) },
                                text = stringResource(R.string.confirm),
                                modifier = Modifier.weight(1f),
                                colors = MiuixButtonDefaults.textButtonColorsPrimary()
                            )
                        }
                    }
                }
            )
        }
    }
}

@Composable
private fun WebUIDialogMaterial(dialog: WebUIDialogRequest?) {
    if (dialog == null) return

    when (dialog) {
        is WebUIDialogRequest.Alert -> {
            ExpressiveDialog(
                onDismissRequest = { dialog.dismiss() },
                confirmButton = {
                    TextButton(onClick = { dialog.dismiss() }) {
                        Text(stringResource(R.string.confirm))
                    }
                },
                text = { ScrollableMessage(dialog.message) }
            )
        }

        is WebUIDialogRequest.Confirm -> {
            ExpressiveDialog(
                onDismissRequest = { dialog.cancel() },
                confirmButton = {
                    TextButton(onClick = { dialog.confirm() }) {
                        Text(stringResource(R.string.confirm))
                    }
                },
                dismissButton = {
                    TextButton(onClick = { dialog.cancel() }) {
                        Text(stringResource(android.R.string.cancel))
                    }
                },
                text = { ScrollableMessage(dialog.message) }
            )
        }

        is WebUIDialogRequest.Prompt -> {
            val inputState = remember(dialog.id) { mutableStateOf(dialog.defaultValue) }
            ExpressiveDialog(
                onDismissRequest = { dialog.cancel() },
                confirmButton = {
                    TextButton(onClick = { dialog.confirm(inputState.value) }) {
                        Text(stringResource(R.string.confirm))
                    }
                },
                dismissButton = {
                    TextButton(onClick = { dialog.cancel() }) {
                        Text(stringResource(android.R.string.cancel))
                    }
                },
                text = {
                    Column {
                        ScrollableMessage(
                            message = dialog.message,
                            modifier = Modifier.weight(1f, fill = false)
                        )
                        Spacer(Modifier.height(8.dp))
                        OutlinedTextField(
                            value = inputState.value,
                            onValueChange = { inputState.value = it },
                            modifier = Modifier.fillMaxWidth()
                        )
                    }
                }
            )
        }
    }
}

@Composable
private fun ScrollableMessage(message: String, modifier: Modifier = Modifier) {
    Column(modifier = modifier.verticalScroll(rememberScrollState())) {
        Text(message)
    }
}
