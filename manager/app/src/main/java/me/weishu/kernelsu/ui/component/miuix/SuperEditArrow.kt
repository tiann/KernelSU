package me.weishu.kernelsu.ui.component.miuix

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.byValue
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.util.LocalPageBackdrop
import top.yukonga.miuix.kmp.basic.BasicComponentColors
import top.yukonga.miuix.kmp.basic.BasicComponentDefaults
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.glass.GlassDialog
import top.yukonga.miuix.kmp.glass.GlassDialogButton
import top.yukonga.miuix.kmp.glass.GlassDialogButtonRole
import top.yukonga.miuix.kmp.glass.GlassTextField
import top.yukonga.miuix.kmp.preference.ArrowPreference
import top.yukonga.miuix.kmp.theme.MiuixTheme

private val IntInputTransformation = InputTransformation.byValue { _, input ->
    val start = if (input.firstOrNull() == '-') 1 else 0
    val limit = Int.MAX_VALUE.toLong() + start
    var magnitude = 0L
    var filtered: StringBuilder? = null
    for (index in start until input.length) {
        val digit = input[index] - '0'
        val next = magnitude * 10 + digit
        if (digit in 0..9 && next <= limit) {
            magnitude = next
            filtered?.append(input[index])
        } else if (filtered == null) {
            filtered = StringBuilder().append(input, 0, index)
        }
    }
    filtered ?: input
}

@Composable
fun SuperEditArrow(
    modifier: Modifier = Modifier,
    title: String,
    titleColor: BasicComponentColors = BasicComponentDefaults.titleColor(),
    defaultValue: Int = -1,
    summaryColor: BasicComponentColors = BasicComponentDefaults.summaryColor(),
    startAction: @Composable (() -> Unit)? = null,
    insideMargin: PaddingValues = BasicComponentDefaults.InsideMargin,
    enabled: Boolean = true,
    onValueChange: ((Int) -> Unit)? = null
) {
    val showDialog = remember { mutableStateOf(false) }
    var field by remember { mutableStateOf<TextFieldState?>(null) }

    ArrowPreference(
        title = title,
        titleColor = titleColor,
        summary = defaultValue.toString(),
        summaryColor = summaryColor,
        startAction = startAction,
        modifier = modifier,
        insideMargin = insideMargin,
        onClick = {
            field = TextFieldState(defaultValue.toString())
            showDialog.value = true
        },
        holdDownState = showDialog.value,
        enabled = enabled
    )

    field?.let {
        EditDialog(
            title = title,
            show = showDialog.value,
            onDismissRequest = { showDialog.value = false },
            field = it,
            onValueChange = { value -> onValueChange?.invoke(value) },
        )
    }

}

@Composable
private fun EditDialog(
    title: String,
    show: Boolean,
    onDismissRequest: () -> Unit,
    field: TextFieldState,
    onValueChange: (Int) -> Unit,
) {
    val canConfirm by remember(field) { derivedStateOf { !field.text.contentEquals("-") } }

    GlassDialog(
        backdrop = LocalPageBackdrop.current,
        show = show,
        title = title,
        onDismissRequest = onDismissRequest,
        content = {
            GlassTextField(
                modifier = Modifier.padding(bottom = 16.dp),
                state = field,
                lineLimits = TextFieldLineLimits.SingleLine,
                inputTransformation = IntInputTransformation,
                keyboardOptions = KeyboardOptions(
                    keyboardType = KeyboardType.Number,
                ),
            )
            Row(
                horizontalArrangement = Arrangement.SpaceBetween
            ) {
                GlassDialogButton(
                    onClick = onDismissRequest,
                    modifier = Modifier.weight(1f)
                ) {
                    Text(stringResource(android.R.string.cancel), style = MiuixTheme.textStyles.button)
                }
                Spacer(Modifier.width(20.dp))
                GlassDialogButton(
                    onClick = {
                        val text = field.text.toString()
                        val value = if (text.isEmpty()) 0 else text.toIntOrNull() ?: return@GlassDialogButton
                        onDismissRequest()
                        onValueChange(value)
                    },
                    enabled = canConfirm,
                    modifier = Modifier.weight(1f),
                    role = GlassDialogButtonRole.Primary,
                ) {
                    Text(stringResource(R.string.confirm), style = MiuixTheme.textStyles.button)
                }
            }
        }
    )
}
