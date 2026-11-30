package me.weishu.kernelsu.ui.component.profile.dialogs

import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import com.itos.coui.dialog.CouiDialogAction
import com.itos.coui.dialog.CouiDialogActionStyle
import com.itos.coui.dialog.CouiSingleChoiceItem
import com.itos.coui.dialog.SingleChoiceDialog
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle
import me.weishu.kernelsu.ui.component.material.ExpressiveDialog
import me.weishu.kernelsu.ui.component.material.SegmentedColumn
import me.weishu.kernelsu.ui.component.material.SegmentedRadioItem

@Composable
fun <T : Any> SingleSelectDialog(
    title: String,
    items: List<T>,
    selectedItem: T,
    itemTitle: (T) -> String,
    onConfirm: (T) -> Unit,
    onDismiss: () -> Unit,
    visible: Boolean,
    confirmActionStyle: CouiDialogActionStyle = CouiDialogActionStyle.Secondary,
) {
    val coui = LocalUiStyle.current == UiStyle.Coui
    if (!coui && !visible) return

    var selected by remember { mutableStateOf(selectedItem) }
    val accept: () -> Unit = {
        onConfirm(selected)
        onDismiss()
    }
    val confirmText = stringResource(R.string.confirm)
    val cancelText = stringResource(android.R.string.cancel)
    if (coui) {
        LaunchedEffect(visible) {
            if (visible) selected = selectedItem
        }
        SingleChoiceDialog(
            visible = visible,
            title = title,
            items = items.map { CouiSingleChoiceItem(value = it, text = itemTitle(it)) },
            selectedValue = selected,
            onItemSelected = { selected = it },
            onDismissRequest = onDismiss,
            actionRows = listOf(
                listOf(
                    CouiDialogAction(cancelText, onDismiss),
                    CouiDialogAction(confirmText, accept, style = confirmActionStyle),
                ),
            ),
        )
        return
    }

    ExpressiveDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            SegmentedColumn(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                content = items.map { item ->
                    {
                        SegmentedRadioItem(
                            title = itemTitle(item),
                            selected = selected == item,
                            onClick = { selected = item }
                        )
                    }
                }
            )
        },
        confirmButton = {
            TextButton(onClick = accept) {
                Text(confirmText)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(cancelText)
            }
        }
    )
}
