package me.weishu.kernelsu.ui.component.uninstalldialog

import androidx.compose.runtime.Composable
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode

@Composable
fun UninstallDialog(
    show: Boolean,
    onDismissRequest: () -> Unit,
    restoreOnly: Boolean = false
) {
    when (LocalUiMode.current) {
        UiMode.Miuix -> UninstallDialogMiuix(show, onDismissRequest, restoreOnly)
        UiMode.Material -> UninstallDialogMaterial(show, onDismissRequest, restoreOnly)
    }
}
