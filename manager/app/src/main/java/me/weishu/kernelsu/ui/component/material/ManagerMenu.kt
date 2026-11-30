package me.weishu.kernelsu.ui.component.material

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.CheckableDropdownMenuItem
import androidx.compose.material3.DropdownMenuGroup
import androidx.compose.material3.DropdownMenuPopup
import androidx.compose.material3.Icon
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.SelectableDropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.itos.coui.menu.CouiMenuItem
import com.itos.coui.menu.Menu
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle

@Composable
internal fun <T> ManagerTopBarMenu(
    expanded: Boolean,
    onExpandedChange: (Boolean) -> Unit,
    items: List<CouiMenuItem<T>>,
    onItemClick: (T) -> Unit,
    trailingGroup: List<CouiMenuItem<T>> = emptyList(),
    materialMenuInsideButton: Boolean = true,
    materialSelectionCheck: Boolean = false,
    materialTextPrefix: String = "",
    iconSize: Dp = ManagerTopBarIconSize,
    buttonContent: @Composable () -> Unit,
) {
    if (LocalUiStyle.current == UiStyle.Coui) {
        Box {
            ManagerTopBarButton(onClick = { onExpandedChange(true) }, iconSize = iconSize, content = buttonContent)
            Menu(
                expanded = expanded,
                onDismissRequest = { onExpandedChange(false) },
                items = items + trailingGroup.mapIndexed { index, item ->
                    item.copy(dividerBefore = index == 0)
                },
                onItemClick = { onItemClick(it.value) },
                offset = DpOffset(0.dp, 4.dp),
            )
        }
    } else {
        val menu: @Composable () -> Unit = {
            DropdownMenuPopup(expanded = expanded, onDismissRequest = { onExpandedChange(false) }) {
                val groups = if (trailingGroup.isEmpty()) listOf(items) else listOf(items, trailingGroup)
                groups.forEachIndexed { groupIndex, group ->
                    if (groupIndex > 0) Spacer(Modifier.height(MenuDefaults.GroupSpacing))
                    DropdownMenuGroup(
                        shapes = if (groups.size == 1) {
                            MenuDefaults.groupShapes()
                        } else {
                            MenuDefaults.groupShape(index = groupIndex, count = groups.size)
                        },
                    ) {
                        group.forEachIndexed { index, item ->
                            val shapes = MenuDefaults.itemShape(index = index, count = group.size)
                            val checked = item.checked
                            val text: @Composable () -> Unit = { Text(materialTextPrefix + item.text) }
                            val checkIcon: @Composable () -> Unit = {
                                Icon(Icons.Filled.Check, null, Modifier.size(MenuDefaults.LeadingIconSize))
                            }
                            if (checked != null) {
                                CheckableDropdownMenuItem(
                                    text = text,
                                    checked = checked,
                                    checkedLeadingIcon = checkIcon,
                                    onCheckedChange = { onItemClick(item.value) },
                                    shapes = shapes,
                                )
                            } else {
                                SelectableDropdownMenuItem(
                                    text = text,
                                    selected = item.selected,
                                    selectedLeadingIcon = if (materialSelectionCheck) checkIcon else null,
                                    onClick = { onItemClick(item.value) },
                                    shapes = shapes,
                                )
                            }
                        }
                    }
                }
            }
        }
        ManagerTopBarButton(onClick = { onExpandedChange(true) }) {
            buttonContent()
            if (materialMenuInsideButton) menu()
        }
        if (!materialMenuInsideButton) menu()
    }
}
