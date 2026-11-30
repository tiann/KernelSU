package me.weishu.kernelsu.ui.component.material

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.pointerInput

internal val LocalToolbarPagerGestures = staticCompositionLocalOf<ToolbarPagerGestures?> { null }

internal class ToolbarPagerGestures {
    private val toolbarPointers = mutableSetOf<PointerId>()

    fun toolbarControl(): Modifier = Modifier.pointerInput(this) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            toolbarPointers += down.id
            try {
                do {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                } while (event.changes.any { it.pressed })
            } finally {
                toolbarPointers -= down.id
            }
        }
    }

    fun beforePager(): Modifier = Modifier.pointerInput(this) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            var event = awaitPointerEvent(PointerEventPass.Initial)
            // The toolbar saw the down event after this ancestor. Claim movement before the pager's Initial pass.
            if (down.id !in toolbarPointers) return@awaitEachGesture
            var pointer = down.id
            var origin = down.position
            var dragging = false
            while (true) {
                val change = event.changes.firstOrNull { it.id == pointer && it.pressed }
                    ?: event.changes.firstOrNull { it.pressed }
                    ?: break
                if (change.id != pointer) {
                    pointer = change.id
                    origin = change.position
                }
                if (dragging || (change.position - origin).getDistance() > viewConfiguration.touchSlop) {
                    dragging = true
                    event.changes.forEach {
                        if (it.pressed && it.position != it.previousPosition) it.consume()
                    }
                }
                event = awaitPointerEvent(PointerEventPass.Initial)
            }
        }
    }
}
