package me.weishu.kernelsu.ui.component.profile.dialogs

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.itos.coui.checkbox.Checkbox as CouiCheckbox
import com.itos.coui.effect.couiButtonFeedback
import com.itos.coui.layout.Divider as CouiDivider
import com.itos.coui.layout.Group as CouiGroup
import com.itos.coui.layout.Item as CouiItem
import com.itos.coui.scroll.couiVerticalScroll
import com.itos.coui.search.SearchBar as CouiSearchBar
import com.itos.coui.search.rememberCouiSearchBarState
import com.itos.coui.sheet.BottomSheet as CouiBottomSheet
import com.itos.coui.sheet.CouiSheetButton
import com.itos.coui.sheet.rememberCouiSheetSurfaceBackdrop
import com.itos.coui.text.CouiTextKind
import com.itos.coui.text.Text as CouiText
import com.itos.coui.theme.CouiTheme
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle
import me.weishu.kernelsu.ui.component.material.CouiGroupEdgePadding
import me.weishu.kernelsu.ui.component.material.expressiveBottomSheetShape
import me.weishu.kernelsu.ui.component.material.SegmentedCheckboxItem
import me.weishu.kernelsu.ui.component.material.SegmentedColumn
import top.yukonga.miuix.kmp.nav.gesture.WindowNavigationEventBridge

@Composable
fun <T> MultiSelectDialog(
    title: String,
    subtitle: String? = null,
    items: List<T>,
    selectedItems: Set<T>,
    itemTitle: (T) -> String,
    itemSubtitle: (T) -> String?,
    maxSelection: Int = Int.MAX_VALUE,
    onSelectionChange: (Set<T>) -> Unit,
    onDismiss: () -> Unit,
    visible: MutableState<Boolean>,
) {
    val coui = LocalUiStyle.current == UiStyle.Coui
    if (!coui && !visible.value) return

    val content: @Composable () -> Unit = {
        MultiSelectContent(
            title, subtitle, items, selectedItems, itemTitle, itemSubtitle,
            maxSelection, onSelectionChange, onDismiss, coui, visible.value,
        )
    }
    if (coui) {
        // 面板窗口自行处理返回手势，避免把同一事件转发给页面导航。
        CouiBottomSheet(
            visible = visible,
            onDismissRequest = onDismiss,
            nestedScrollEnabled = true,
            scrollableContent = false,
            titleContent = { CouiText(text = title, kind = CouiTextKind.SheetTitle) },
            leadingButton = CouiSheetButton(onClick = onDismiss, label = stringResource(R.string.close), enabled = visible.value),
        ) {
            content()
        }
    } else {
        ModalBottomSheet(
            onDismissRequest = onDismiss,
            shape = expressiveBottomSheetShape(),
            sheetState = rememberBottomSheetState(initialValue = SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded))
        ) {
            WindowNavigationEventBridge()
            content()
        }
    }
}

@Composable
private fun <T> MultiSelectContent(
    title: String,
    subtitle: String?,
    items: List<T>,
    selectedItems: Set<T>,
    itemTitle: (T) -> String,
    itemSubtitle: (T) -> String?,
    maxSelection: Int,
    onSelectionChange: (Set<T>) -> Unit,
    onDismiss: () -> Unit,
    coui: Boolean,
    visible: Boolean,
) {
    var searchQuery by remember { mutableStateOf("") }
    val filteredItems = remember(items, searchQuery) {
        if (searchQuery.isBlank()) {
            items
        } else {
            items.filter { item ->
                itemTitle(item).contains(searchQuery, ignoreCase = true) ||
                        itemSubtitle(item)?.contains(searchQuery, ignoreCase = true) == true
            }
        }
    }
    val updateSelection: (T, Boolean) -> Unit = { item, isChecked ->
        val newSelection = selectedItems.toMutableSet()
        if (isChecked && newSelection.size < maxSelection) {
            newSelection.add(item)
        } else if (!isChecked) {
            newSelection.remove(item)
        }
        onSelectionChange(newSelection)
    }

    if (coui) {
        var searchExpanded by remember { mutableStateOf(false) }
        val dark = CouiTheme.isDark
        val scroll = rememberScrollState()
        Column(modifier = Modifier.fillMaxWidth()) {
            if (subtitle != null) {
                CouiText(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
                    text = subtitle,
                    kind = CouiTextKind.ItemSummary,
                    color = CouiTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
            }
            CouiSearchBar(
                state = rememberCouiSearchBarState(searchExpanded),
                query = searchQuery,
                onQueryChange = { searchQuery = it },
                onExpandedChange = { expanded ->
                    searchExpanded = expanded
                    if (!expanded) searchQuery = ""
                },
                placeholder = stringResource(android.R.string.search_go),
                cancelText = stringResource(android.R.string.cancel),
                clearDescription = stringResource(R.string.close),
                backdrop = rememberCouiSheetSurfaceBackdrop(),
                enabled = visible,
            )
            CouiGroup(
                modifier = Modifier
                    .weight(1f, fill = false)
                    .couiVerticalScroll(scroll, enabled = visible)
                    .padding(bottom = 24.dp),
            ) {
                if (filteredItems.size > 1) Spacer(Modifier.height(CouiGroupEdgePadding))
                filteredItems.forEachIndexed { index, item ->
                    key(item) {
                        if (index > 0) CouiDivider()
                        val checked = item in selectedItems
                        val interaction = remember { MutableInteractionSource() }
                        val summary = itemSubtitle(item)
                        CouiItem(
                            modifier = Modifier.couiButtonFeedback(dark, interaction, visible, list = true)
                                .toggleable(checked, interaction, null, visible, Role.Checkbox) { updateSelection(item, it) },
                            title = { CouiText(text = itemTitle(item), kind = CouiTextKind.ItemTitle) },
                            summary = summary?.let { { CouiText(text = it, kind = CouiTextKind.ItemSummary) } },
                            trailing = { CouiCheckbox(checked = checked, enabled = visible) },
                        )
                    }
                }
                if (filteredItems.size > 1) Spacer(Modifier.height(CouiGroupEdgePadding))
            }
        }
    } else {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 24.dp)
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.fillMaxWidth()
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = title,
                        style = MaterialTheme.typography.titleLarge
                    )
                    if (subtitle != null) {
                        Text(
                            text = subtitle,
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
                IconButton(onClick = onDismiss) {
                    Icon(Icons.Filled.Close, contentDescription = null)
                }
            }

            OutlinedTextField(
                value = searchQuery,
                onValueChange = { searchQuery = it },
                modifier = Modifier.fillMaxWidth(),
                leadingIcon = { Icon(Icons.Filled.Search, contentDescription = null) },
                trailingIcon = {
                    if (searchQuery.isNotEmpty()) {
                        IconButton(onClick = { searchQuery = "" }) {
                            Icon(Icons.Filled.Close, contentDescription = null)
                        }
                    }
                },
                singleLine = true
            )

            SegmentedColumn(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f, fill = false)
                    .verticalScroll(rememberScrollState()),
                content = filteredItems.map { item ->
                    {
                        SegmentedCheckboxItem(
                            title = itemTitle(item),
                            summary = itemSubtitle(item),
                            colors = ListItemDefaults.segmentedColors().copy(
                                containerColor = MaterialTheme.colorScheme.surface,
                                contentColor = Color.Unspecified
                            ),
                            checked = selectedItems.contains(item),
                            onCheckedChange = { updateSelection(item, it) }
                        )
                    }
                }
            )
        }
    }
}
