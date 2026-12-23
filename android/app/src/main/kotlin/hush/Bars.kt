package hush

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalInspectionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlin.math.sin
import kotlinx.coroutines.delay

/** Three bars that move while the song next to them plays. */
@Composable
fun Bars(moving: Boolean) {
    val p = LocalPalette.current
    val still = LocalInspectionMode.current || !LocalMoves.current
    val time by produceState(0f, moving, still) {
        val start = System.nanoTime()
        while (moving && !still) {
            value = (System.nanoTime() - start) / 1e9f
            delay(40)
        }
    }
    Canvas(Modifier.size(16.dp).semantics { contentDescription = "Playing now" }) {
        val unit = size.width / 16
        for ((index, rest) in listOf(6f, 10f, 4f).withIndex()) {
            val height = if (moving && !still) 6.5f + 4f * sin(time * (5.1f + index * 1.3f) + index * 2f) else rest
            drawRoundRect(
                p.text, Offset((2f + index * 4.5f) * unit, (13f - height) * unit), Size(3f * unit, height * unit),
                CornerRadius(unit),
            )
        }
    }
}
