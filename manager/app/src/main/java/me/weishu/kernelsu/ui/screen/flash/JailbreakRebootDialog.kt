package me.weishu.kernelsu.ui.screen.flash

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.component.dialog.ModalGlassDialog
import me.weishu.kernelsu.ui.component.dialog.dialogActionFocus
import me.weishu.kernelsu.ui.component.material.ExpressiveDialog
import me.weishu.kernelsu.ui.util.RebootSuggestion
import top.yukonga.miuix.kmp.basic.Text as MiuixText
import top.yukonga.miuix.kmp.glass.GlassDialogButton
import top.yukonga.miuix.kmp.glass.GlassDialogButtonRole
import top.yukonga.miuix.kmp.theme.MiuixTheme

@Composable
internal fun JailbreakRebootDialog(
    show: Boolean,
    onChoose: (RebootSuggestion) -> Unit,
) {
    val title = stringResource(R.string.reboot_options)
    val warning = stringResource(R.string.jailbreak_module_reboot_warning)
    val soft = stringResource(R.string.reboot_soft)
    val full = stringResource(R.string.reboot_full)
    val later = stringResource(R.string.reboot_later)
    val onSoft = { onChoose(RebootSuggestion.SOFT) }
    val onFull = { onChoose(RebootSuggestion.HARD) }
    val onLater = { onChoose(RebootSuggestion.NONE) }

    when (LocalUiMode.current) {
        UiMode.Material -> if (show) {
            ExpressiveDialog(
                onDismissRequest = onLater,
                title = { Text(title) },
                text = { Text(warning) },
                confirmButton = {
                    Column(horizontalAlignment = Alignment.End) {
                        Button(onClick = onSoft) { Text(soft) }
                        TextButton(onClick = onFull) { Text(full) }
                        TextButton(onClick = onLater) { Text(later) }
                    }
                },
            )
        }

        UiMode.Miuix -> {
            val softFocus = remember { FocusRequester() }
            val laterFocus = remember { FocusRequester() }
            ModalGlassDialog(
                show = show,
                initialFocus = laterFocus,
                firstFocus = softFocus,
                lastFocus = laterFocus,
                title = title,
                summary = warning,
                onDismissRequest = onLater,
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    GlassDialogButton(
                        modifier = Modifier.fillMaxWidth().dialogActionFocus(softFocus),
                        onClick = onSoft,
                        role = GlassDialogButtonRole.Primary,
                    ) {
                        MiuixText(soft, style = MiuixTheme.textStyles.button)
                    }
                    GlassDialogButton(modifier = Modifier.fillMaxWidth(), onClick = onFull) {
                        MiuixText(full, style = MiuixTheme.textStyles.button)
                    }
                    GlassDialogButton(
                        modifier = Modifier.fillMaxWidth().dialogActionFocus(laterFocus),
                        onClick = onLater,
                    ) {
                        MiuixText(later, style = MiuixTheme.textStyles.button)
                    }
                }
            }
        }
    }
}
