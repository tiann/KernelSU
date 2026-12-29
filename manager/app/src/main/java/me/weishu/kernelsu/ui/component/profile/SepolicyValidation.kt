package me.weishu.kernelsu.ui.component.profile

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import kotlinx.coroutines.delay
import me.weishu.kernelsu.ui.util.isSepolicyValid

internal val SELinuxDomainRegex = Regex("^[a-z_]+:[a-z0-9_]+:[a-z0-9_]+(:[a-z0-9_]+)?$")

@Composable
internal fun rememberSepolicyValidity(rules: String, active: Boolean = true): Boolean? {
    val validity = remember(rules, active) { mutableStateOf<Boolean?>(null) }
    if (active) {
        LaunchedEffect(rules) {
            delay(250)
            validity.value = isSepolicyValid(rules)
        }
    }
    return validity.value
}
