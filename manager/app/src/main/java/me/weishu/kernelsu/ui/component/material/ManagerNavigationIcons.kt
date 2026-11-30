package me.weishu.kernelsu.ui.component.material

import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import com.itos.coui.R as CouiR
import me.weishu.kernelsu.R
import me.weishu.kernelsu.ui.LocalUiStyle
import me.weishu.kernelsu.ui.UiStyle

@Composable
internal fun ManagerAddIcon(contentDescription: String?) {
    if (LocalUiStyle.current == UiStyle.Coui) {
        Icon(painterResource(R.drawable.manager_coui_add), contentDescription)
    } else {
        Icon(Icons.Filled.Add, contentDescription)
    }
}

@Composable
fun ManagerNextIcon(modifier: Modifier = Modifier) {
    if (LocalUiStyle.current == UiStyle.Coui) {
        Icon(painterResource(R.drawable.manager_coui_next), contentDescription = null, modifier = modifier)
    } else {
        Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null, modifier = modifier)
    }
}

@Composable
internal fun CouiPopupIcon(modifier: Modifier = Modifier, contentDescription: String? = null) {
    Icon(painterResource(CouiR.drawable.coui_pop_up_next), contentDescription, modifier)
}

@Composable
fun ManagerMenuIcon(contentDescription: String?) {
    if (LocalUiStyle.current == UiStyle.Coui) {
        CouiPopupIcon(contentDescription = contentDescription)
    } else {
        Icon(Icons.Filled.MoreVert, contentDescription)
    }
}

@Composable
fun ManagerMoreIcon(contentDescription: String?) {
    if (LocalUiStyle.current == UiStyle.Coui) {
        Icon(painterResource(R.drawable.manager_coui_more), contentDescription)
    } else {
        Icon(Icons.Filled.MoreVert, contentDescription)
    }
}
