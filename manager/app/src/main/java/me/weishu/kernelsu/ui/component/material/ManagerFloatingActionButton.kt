package me.weishu.kernelsu.ui.component.material

import android.os.Build
import android.util.Log
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SmallExtendedFloatingActionButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.itos.coui.effect.CouiFloatingRenderer
import com.itos.coui.effect.couiButtonFeedback
import com.itos.coui.floatingactionbutton.CouiFabDefaults
import com.itos.coui.floatingactionbutton.Fab
import com.itos.coui.shape.CouiShape
import com.itos.coui.theme.CouiTheme
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle

@Composable
fun ManagerFloatingActionButton(
    onClick: () -> Unit,
    expanded: Boolean,
    icon: @Composable () -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    size: Dp = 48.dp,
    showLabelInCoui: Boolean = true,
) {
    if (LocalUiStyle.current != UiStyle.Coui) {
        SmallExtendedFloatingActionButton(
            onClick = onClick,
            expanded = expanded,
            icon = icon,
            text = {
                val layout = rememberTextMeasurer().measure(
                    label, style = LocalTextStyle.current, overflow = TextOverflow.Clip, softWrap = false, maxLines = 1,
                )
                with(LocalDensity.current) {
                    FabLabel(layout, Modifier.size(layout.size.width.toDp(), layout.size.height.toDp()))
                }
            },
            modifier = modifier,
        )
        return
    }

    val labelStart = 48.dp
    val labelEnd = 16.dp
    val labelLayout = if (showLabelInCoui) {
        rememberTextMeasurer().measure(
            label, style = MaterialTheme.typography.labelLarge, overflow = TextOverflow.Clip, softWrap = false, maxLines = 1,
        )
    } else null
    val width = if (labelLayout != null) {
        val labelWidth = with(LocalDensity.current) { labelLayout.size.width.toDp() }
        val expandedWidth = labelStart + labelWidth + labelEnd
        animateDpAsState(if (expanded) expandedWidth else size, label = "COUI FAB width").value
    } else size
    val shape = remember(size) { CouiShape(size / 2, cornerWeight = 2f) }
    val buttonModifier = modifier.width(width).height(size)
    val content: @Composable () -> Unit = {
        Box(Modifier.fillMaxSize().semantics { contentDescription = label }) {
            Box(
                Modifier.width(if (showLabelInCoui) 56.dp else size).fillMaxHeight().clearAndSetSemantics {},
                contentAlignment = Alignment.Center,
            ) { icon() }
            if (labelLayout != null) {
                FabLabel(labelLayout, Modifier.fillMaxSize().padding(start = labelStart, end = labelEnd))
            }
        }
    }
    val backdrop = LocalManagerCouiBodyBackdrop.current
    if (Build.VERSION.SDK_INT >= 34 && backdrop != null) {
        val renderer = remember {
            runCatching { CouiFloatingRenderer.standalone() }.getOrElse { error ->
                Log.w("ManagerFab", "Unable to initialize the COUI FAB renderer", error)
                null
            }
        }
        if (renderer != null) {
            Fab(
                modifier = buttonModifier,
                backdrop = backdrop,
                renderer = renderer,
                onClick = onClick,
                shape = shape,
                foregroundComposition = true,
                content = content,
            )
            return
        }
    }

    val source = remember { MutableInteractionSource() }
    Box(
        modifier = buttonModifier.clip(shape)
            .background(CouiTheme.colorScheme.controlAccent)
            .couiButtonFeedback(CouiTheme.isDark, source)
            .clickable(source, null, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        CompositionLocalProvider(LocalContentColor provides CouiFabDefaults.contentColor, content = content)
    }
}

@Composable
private fun FabLabel(layout: TextLayoutResult, modifier: Modifier) {
    val color = LocalContentColor.current
    // Only the drawing area receives the animated width. The line layout stays independent of it.
    Canvas(modifier.clipToBounds()) {
        val start = if (layoutDirection == LayoutDirection.Ltr) 0f else size.width - layout.size.width
        drawText(layout, color = color, topLeft = Offset(start, (size.height - layout.size.height) / 2f))
    }
}
