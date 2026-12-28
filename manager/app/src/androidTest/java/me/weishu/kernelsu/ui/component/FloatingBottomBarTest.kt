package me.weishu.kernelsu.ui.component

import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.theme.KernelSUTheme
import org.junit.Rule
import org.junit.Test
import top.yukonga.miuix.kmp.blur.rememberLayerBackdrop
import top.yukonga.miuix.kmp.material.isRuntimeShaderSupported

class FloatingBottomBarTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun switchesTabsWithDeviceSupportedEffects() {
        val tabs = listOf("Home", "Settings")
        compose.setContent {
            KernelSUTheme(uiMode = UiMode.Miuix) {
                var selected by remember { mutableIntStateOf(0) }
                FloatingBottomBar(
                    selectedIndex = selected,
                    onSelected = { selected = it },
                    backdrop = rememberLayerBackdrop(),
                    tabsCount = tabs.size,
                    isBlurEnabled = isRuntimeShaderSupported(),
                ) { activateTab ->
                    tabs.forEachIndexed { index, label ->
                        FloatingBottomBarItem(
                            selected = selected == index,
                            onClick = { activateTab(index) },
                            modifier = Modifier.defaultMinSize(minWidth = 76.dp),
                        ) { BasicText(label) }
                    }
                }
            }
        }

        compose.onNodeWithText("Home").assertIsSelected()
        compose.onNodeWithText("Settings").performTouchInput { click() }.assertIsSelected()
        compose.onNodeWithText("Home").performClick().assertIsSelected()
    }
}
