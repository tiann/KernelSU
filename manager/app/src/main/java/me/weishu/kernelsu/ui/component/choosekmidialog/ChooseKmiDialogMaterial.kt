package me.weishu.kernelsu.ui.component.choosekmidialog

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.itos.coui.dialog.CouiDialogAction
import com.itos.coui.dialog.CouiDialogDefaults
import com.itos.coui.dialog.Dialog as CouiDialog
import com.itos.coui.menu.rememberCouiWindowBackdrop
import com.itos.coui.theme.CouiTheme
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle
import me.weishu.kernelsu.ui.component.material.ExpressiveDialog
import me.weishu.kernelsu.ui.component.material.SegmentedColumn
import me.weishu.kernelsu.ui.component.material.SegmentedRadioItem
import me.weishu.kernelsu.ui.util.getCurrentKmi
import me.weishu.kernelsu.ui.util.getSupportedKmis

@Composable
fun ChooseKmiDialogMaterial(
    show: Boolean,
    onDismissRequest: () -> Unit,
    onSelected: (String?) -> Unit
) {
    val useCoui = LocalUiStyle.current == UiStyle.Coui
    if (!show && !useCoui) return

    val supportedKMIs by produceState(emptyList(), show) {
        if (show) value = getSupportedKmis()
    }

    val currentKmi by produceState("", show) {
        if (show) value = getCurrentKmi()
    }

    val selectedKmi = remember(currentKmi) { mutableStateOf(currentKmi) }
    val dismiss: () -> Unit = {
        onDismissRequest()
        selectedKmi.value = currentKmi
    }
    val confirm: () -> Unit = {
        onSelected(selectedKmi.value)
        onDismissRequest()
    }
    val canConfirm = supportedKMIs.contains(selectedKmi.value)
    val title = stringResource(R.string.select_kmi)
    val confirmText = stringResource(R.string.confirm)
    val cancelText = stringResource(android.R.string.cancel)
    val options: @Composable () -> Unit = {
        SegmentedColumn(
            content = supportedKMIs.map { kmi ->
                {
                    SegmentedRadioItem(
                        title = kmi,
                        summary = if (kmi == currentKmi) stringResource(R.string.current_device_kmi) else null,
                        selected = selectedKmi.value == kmi,
                        onClick = { selectedKmi.value = kmi }
                    )
                }
            }
        )
    }

    if (useCoui) {
        LaunchedEffect(show) {
            if (show) selectedKmi.value = currentKmi
        }
        val backdrop = rememberCouiWindowBackdrop()
        CouiDialog(
            visible = show,
            onDismissRequest = dismiss,
            title = title,
            confirmAction = CouiDialogAction(confirmText, confirm, enabled = show && canConfirm),
            dismissAction = CouiDialogAction(cancelText, dismiss, enabled = show),
            backdrop = backdrop,
            material = if (backdrop != null && CouiDialogDefaults.isMaterialSupported()) {
                CouiDialogDefaults.material(CouiTheme.isDark)
            } else null,
        ) { options() }
    } else {
        ExpressiveDialog(
            onDismissRequest = dismiss,
            confirmButton = {
                TextButton(onClick = confirm, enabled = canConfirm) {
                    Text(confirmText)
                }
            },
            dismissButton = {
                TextButton(onClick = dismiss) {
                    Text(cancelText)
                }
            },
            title = {
                Text(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(bottom = 16.dp),
                    text = title,
                    textAlign = TextAlign.Center
                )
            },
            text = options,
        )
    }
}
