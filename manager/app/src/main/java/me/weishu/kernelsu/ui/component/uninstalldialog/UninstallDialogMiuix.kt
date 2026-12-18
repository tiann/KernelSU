package me.weishu.kernelsu.ui.component.uninstalldialog

import android.os.Parcelable
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import kotlinx.parcelize.Parcelize
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.component.dialog.ConfirmDialogVisualsImpl
import me.weishu.kernelsu.ui.component.dialog.GlassConfirmDialog
import me.weishu.kernelsu.ui.component.dialog.ModalGlassDialog
import me.weishu.kernelsu.ui.component.dialog.dialogActionFocus
import me.weishu.kernelsu.ui.navigation3.LocalNavigator
import me.weishu.kernelsu.ui.navigation3.Route
import me.weishu.kernelsu.ui.screen.flash.FlashIt
import me.weishu.kernelsu.ui.screen.flash.UninstallType
import me.weishu.kernelsu.ui.screen.flash.UninstallType.PERMANENT
import me.weishu.kernelsu.ui.screen.flash.UninstallType.RESTORE_STOCK_IMAGE
import top.yukonga.miuix.kmp.basic.Icon
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.glass.GlassCard
import top.yukonga.miuix.kmp.glass.GlassDialogButton
import top.yukonga.miuix.kmp.icon.MiuixIcons
import top.yukonga.miuix.kmp.icon.symbol.DeletedApps
import top.yukonga.miuix.kmp.icon.symbol.RepairMode
import top.yukonga.miuix.kmp.preference.ArrowPreference
import top.yukonga.miuix.kmp.symbol.toImageVector
import top.yukonga.miuix.kmp.theme.MiuixTheme

private val uninstallActions = mapOf(
    PERMANENT to (FlashIt.FlashUninstall to MiuixIcons.Symbol.DeletedApps),
    RESTORE_STOCK_IMAGE to (FlashIt.FlashRestore to MiuixIcons.Symbol.RepairMode),
)

@Parcelize
private data class UninstallConfirmation(val type: UninstallType, val closing: Boolean = false) : Parcelable

@Composable
fun UninstallDialogMiuix(
    show: Boolean,
    onDismissRequest: () -> Unit,
    restoreOnly: Boolean = false
) {
    val navigator = LocalNavigator.current
    var confirmation by rememberSaveable { mutableStateOf<UninstallConfirmation?>(null) }
    var acceptingActions by remember(show) { mutableStateOf(show) }
    val cancelFocus = remember { FocusRequester() }
    val firstOptionFocus = remember { FocusRequester() }

    fun closeConfirmation() {
        val request = confirmation ?: return
        if (!request.closing) confirmation = request.copy(closing = true)
    }

    val dismiss = {
        if (acceptingActions) {
            acceptingActions = false
            closeConfirmation()
            onDismissRequest()
        }
    }

    ModalGlassDialog(
        initialFocus = cancelFocus,
        firstFocus = firstOptionFocus,
        show = show,
        onDismissRequest = dismiss,
        insideMargin = DpSize(0.dp, 0.dp),
        content = {
            Text(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 24.dp, bottom = 12.dp),
                text = stringResource(R.string.uninstall),
                fontSize = MiuixTheme.textStyles.title4.fontSize,
                fontWeight = FontWeight.Medium,
                textAlign = TextAlign.Center,
                color = MiuixTheme.colorScheme.onSurface
            )
            GlassCard(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 24.dp),
                insideMargin = PaddingValues(0.dp),
            ) {
                // In late-load (jailbreak) mode only restoring the stock
                // image applies; see UninstallDialogMaterial.
                uninstallActions.filterKeys { !restoreOnly || it == RESTORE_STOCK_IMAGE }.forEach { (type, action) ->
                    ArrowPreference(
                        modifier = if (type == PERMANENT) Modifier.dialogActionFocus(firstOptionFocus) else Modifier,
                        onClick = {
                            if (acceptingActions && confirmation?.closing != false) {
                                confirmation = UninstallConfirmation(type)
                            }
                        },
                        title = stringResource(type.title),
                        startAction = {
                            Icon(
                                imageVector = action.second.toImageVector(),
                                contentDescription = null,
                                modifier = Modifier.padding(end = 4.dp),
                                tint = MiuixTheme.colorScheme.onSurface
                            )
                        },
                        insideMargin = PaddingValues(horizontal = 16.dp, vertical = 12.dp)
                    )
                }
            }
            GlassDialogButton(
                onClick = dismiss,
                modifier = Modifier
                    .dialogActionFocus(cancelFocus)
                    .fillMaxWidth()
                    .padding(top = 12.dp, bottom = 24.dp)
                    .padding(horizontal = 24.dp)
            ) {
                Text(stringResource(id = android.R.string.cancel), style = MiuixTheme.textStyles.button)
            }
        }
    )

    confirmation?.let { request ->
        GlassConfirmDialog(
            visuals = ConfirmDialogVisualsImpl(
                title = stringResource(request.type.title),
                content = stringResource(request.type.message),
                isMarkdown = false,
                isHtml = false,
                confirm = null,
                dismiss = null,
            ),
            show = show && !request.closing,
            confirm = {
                val pending = confirmation
                if (acceptingActions && pending != null && !pending.closing) {
                    dismiss()
                    navigator.push(Route.Flash(uninstallActions.getValue(pending.type).first))
                }
            },
            dismiss = ::closeConfirmation,
        )
    }
}
