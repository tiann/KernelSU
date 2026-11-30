package me.weishu.kernelsu.ui.component.dialog

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.isSpecified
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.itos.coui.dialog.CouiDialogAction
import com.itos.coui.dialog.CouiDialogActionColors
import com.itos.coui.dialog.CouiDialogDefaults
import com.itos.coui.dialog.Dialog as CouiDialog
import com.itos.coui.dialog.LoadingDialog as CouiLoadingDialog
import com.itos.coui.menu.rememberCouiWindowBackdrop
import com.itos.coui.theme.CouiTheme
import me.weishu.kernelsu.R
import me.weishu.kernelsu.data.registry.RegistryUrls
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle
import me.weishu.kernelsu.ui.component.markdown.MarkdownContent
import me.weishu.kernelsu.ui.component.material.ExpressiveDialog

@Composable
fun LoadingDialogMaterial(
    showDialog: MutableState<Boolean>,
) {
    if (LocalUiStyle.current == UiStyle.Coui) {
        val backdrop = rememberCouiWindowBackdrop()
        CouiLoadingDialog(
            visible = showDialog.value,
            message = stringResource(R.string.processing),
            backdrop = backdrop,
            material = if (backdrop != null && CouiDialogDefaults.isMaterialSupported()) {
                CouiDialogDefaults.material(CouiTheme.isDark)
            } else null,
        )
    } else if (showDialog.value) {
        Dialog(
            onDismissRequest = { },
            // Keep the dialog non-dismissible
            properties = DialogProperties(
                dismissOnClickOutside = false,
                dismissOnBackPress = false,
            )
        ) {
            Surface(
                modifier = Modifier.size(100.dp), shape = MaterialTheme.shapes.extraLarge
            ) {
                Box(
                    contentAlignment = Alignment.Center,
                ) {
                    LoadingIndicator()
                }
            }
        }
    }
}

@Composable
fun ConfirmDialogMaterial(
    visuals: ConfirmDialogVisuals,
    confirm: () -> Unit,
    dismiss: () -> Unit,
    showDialog: MutableState<Boolean>
) {
    val close: () -> Unit = {
        dismiss()
        showDialog.value = false
    }
    val accept: () -> Unit = {
        confirm()
        showDialog.value = false
    }
    val confirmText = visuals.confirm ?: stringResource(android.R.string.ok)
    val dismissText = visuals.dismiss ?: stringResource(android.R.string.cancel)

    if (LocalUiStyle.current == UiStyle.Coui) {
        val backdrop = rememberCouiWindowBackdrop()
        val dark = CouiTheme.isDark
        val material = if (backdrop != null && CouiDialogDefaults.isMaterialSupported()) {
            CouiDialogDefaults.material(dark)
        } else null
        val destructiveColors = if (visuals.isDestructive) {
            val colors = CouiDialogDefaults.colors(dark)
            val tint = CouiTheme.materialTintFor(dark)
            val neutral = if (dark) Color(0x1AFFFFFF) else Color(0x14000000)
            val surface = when {
                material == null || (tint.isSpecified && tint.alpha > 0f) -> neutral
                dark -> Color(0x33FFFFFF)
                else -> Color(0xA6FFFFFF)
            }
            CouiDialogActionColors(surface, colors.destructive, neutral, colors.disabledAction)
        } else null
        val useMarkdown = visuals.isRestricted || visuals.isHtml || visuals.isMarkdown
        CouiDialog(
            visible = showDialog.value,
            onDismissRequest = { if (showDialog.value) close() },
            title = visuals.title,
            message = visuals.content.takeUnless { useMarkdown },
            confirmAction = CouiDialogAction(confirmText, accept, enabled = showDialog.value, colors = destructiveColors),
            dismissAction = CouiDialogAction(dismissText, close, enabled = showDialog.value),
            backdrop = backdrop,
            material = material,
        ) {
            if (useMarkdown) visuals.content?.let { ConfirmMarkdown(visuals, it, scrollable = false) }
        }
    } else if (showDialog.value) {
        ExpressiveDialog(
            onDismissRequest = close,
            title = { Text(visuals.title) },
            text = visuals.content?.let { content ->
                {
                    if (visuals.isRestricted || visuals.isHtml || visuals.isMarkdown) {
                        ConfirmMarkdown(visuals, content)
                    } else {
                        Text(content)
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = accept) {
                    Text(confirmText, color = if (visuals.isDestructive) MaterialTheme.colorScheme.error else Color.Unspecified)
                }
            },
            dismissButton = {
                TextButton(onClick = close) {
                    Text(dismissText)
                }
            }
        )
    }
}

@Composable
private fun ConfirmMarkdown(visuals: ConfirmDialogVisuals, content: String, scrollable: Boolean = true) {
    MarkdownContent(
        content = content,
        isMarkdown = !visuals.isHtml,
        // Registry content (and any HTML, which only comes from the registry) is rendered locked down.
        restrictedBaseUrl = RegistryUrls.DEFAULT_BASE_URL.takeIf { visuals.isRestricted || visuals.isHtml },
        scrollable = scrollable,
    )
}
