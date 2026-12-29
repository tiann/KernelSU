package me.weishu.kernelsu.ui.component.choosekmidialog

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.util.LocalPageBackdrop
import me.weishu.kernelsu.ui.util.getSupportedKmis
import me.weishu.kernelsu.ui.util.orderSupportedKmis
import me.weishu.kernelsu.ui.util.resolvePreferredKmi
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.glass.GlassDialog
import top.yukonga.miuix.kmp.glass.GlassDialogButton
import top.yukonga.miuix.kmp.glass.GlassDialogButtonRole
import top.yukonga.miuix.kmp.preference.CheckboxLocation
import top.yukonga.miuix.kmp.preference.CheckboxPreference
import top.yukonga.miuix.kmp.theme.MiuixTheme

@Composable
fun ChooseKmiDialogMiuix(
    show: Boolean,
    preferredKmi: String? = null,
    currentKmi: String = "",
    onDismissRequest: () -> Unit,
    onSelected: (String?) -> Unit
) {
    val supportedKMIs by produceState(initialValue = emptyList()) {
        value = getSupportedKmis()
    }
    val orderedKMIs = rememberSaveable(supportedKMIs) {
        orderSupportedKmis(supportedKMIs)
    }
    val preferred = remember(preferredKmi, currentKmi, orderedKMIs) {
        resolvePreferredKmi(preferredKmi, currentKmi, orderedKMIs)
    }
    val currentSelection = rememberSaveable(currentKmi, preferred, orderedKMIs) {
        mutableStateOf(
            orderedKMIs.firstOrNull { it == preferred }
                ?: orderedKMIs.firstOrNull { it == currentKmi }
                ?: orderedKMIs.firstOrNull()
                ?: preferred
        )
    }
    val cancel = {
        onDismissRequest()
        currentSelection.value = preferred
    }
    GlassDialog(
        backdrop = LocalPageBackdrop.current,
        show = show,
        title = stringResource(R.string.select_kmi),
        summary = stringResource(R.string.current_kmi, currentKmi.let { it.ifBlank { "Unknown" } }),
        onDismissRequest = cancel,
        insideMargin = DpSize(0.dp, 24.dp),
        content = {
            Column(modifier = Modifier.heightIn(max = 500.dp)) {
                LazyColumn(modifier = Modifier.weight(1f, fill = false)) {
                    items(orderedKMIs) { kmi ->
                        CheckboxPreference(
                            title = kmi,
                            summary = if (kmi == preferred) stringResource(R.string.current_device_kmi) else null,
                            insideMargin = PaddingValues(horizontal = 30.dp, vertical = 16.dp),
                            checkboxLocation = CheckboxLocation.End,
                            checked = currentSelection.value == kmi,
                            holdDownState = currentSelection.value == kmi,
                            onCheckedChange = { _ ->
                                currentSelection.value = kmi
                            }
                        )
                    }
                }
                Spacer(Modifier.height(12.dp))
                Row(
                    modifier = Modifier.padding(horizontal = 24.dp),
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    GlassDialogButton(
                        onClick = cancel,
                        modifier = Modifier.weight(1f),
                    ) {
                        Text(stringResource(android.R.string.cancel), style = MiuixTheme.textStyles.button)
                    }
                    Spacer(modifier = Modifier.width(20.dp))
                    GlassDialogButton(
                        enabled = orderedKMIs.contains(currentSelection.value),
                        onClick = {
                            onSelected(currentSelection.value)
                            onDismissRequest()
                        },
                        modifier = Modifier.weight(1f),
                        role = GlassDialogButtonRole.Primary,
                    ) {
                        Text(stringResource(R.string.confirm), style = MiuixTheme.textStyles.button)
                    }
                }
            }
        }
    )
}
