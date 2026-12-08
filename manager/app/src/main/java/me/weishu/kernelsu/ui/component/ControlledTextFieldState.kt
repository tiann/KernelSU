package me.weishu.kernelsu.ui.component

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.text.TextRange

@Composable
internal fun rememberControlledTextFieldState(
    value: String,
    onValueChange: (String) -> Unit,
): TextFieldState {
    val field = remember { TextFieldState(value, TextRange.Zero) }
    val currentValue by rememberUpdatedState(value)
    val updateValue by rememberUpdatedState(onValueChange)
    LaunchedEffect(field) {
        var lastValue = value
        var lastText = value
        snapshotFlow { currentValue to field.text }.collect { (model, input) ->
            val modelChanged = model != lastValue
            lastValue = model
            // Keep the selection and IME intact when the model acknowledges a reported edit.
            if (modelChanged && model != lastText && !model.contentEquals(input)) {
                // Remember the reset before writing it so it isn't reported back as an edit.
                lastText = model
                field.setTextAndPlaceCursorAtEnd(model)
            } else if (!lastText.contentEquals(input)) {
                lastText = input.toString()
                if (lastText != model) updateValue(lastText)
            }
        }
    }
    return field
}
