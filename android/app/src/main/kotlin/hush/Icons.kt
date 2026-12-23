package hush

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

/** The icons of the desktop program, drawn in a box of 16 × 16. */
object Icons {
    private val ink = SolidColor(Color.Black)

    private fun icon(solid: String = "", line: String = "", width: Float = 1.4f) =
        ImageVector.Builder("", 24.dp, 24.dp, 16f, 16f).apply {
            if (solid.isNotEmpty()) {
                addPath(addPathNodes(solid), fill = ink, stroke = ink, strokeLineWidth = 1f, strokeLineJoin = StrokeJoin.Round)
            }
            if (line.isNotEmpty()) {
                addPath(
                    addPathNodes(line), stroke = ink, strokeLineWidth = width,
                    strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round,
                )
            }
        }.build()

    private fun ring(x: Float, y: Float, r: Float) =
        "M${x - r},${y}a$r,$r 0 1,0 ${2 * r},0a$r,$r 0 1,0 ${-2 * r},0z"

    val play = icon("M4.5,2.5L13.5,8L4.5,13.5z")
    val pause = icon("M4,3h2v10h-2zM10,3h2v10h-2z")
    val next = icon("M3,3L10.5,8L3,13zM12,3h1v10h-1z")
    val previous = icon("M13,3L13,13L5.5,8zM3,3h1v10h-1z")
    val shuffle = icon(
        line = "M1,4L4,4L10,12L14.5,12M1,12L4,12L5.6,9.9M8.4,6.1L10,4L14.5,4M12.5,2L14.7,4L12.5,6M12.5,10L14.7,12L12.5,14",
    )
    private const val TURN =
        "M10,3.5L3.5,3.5L1.5,5.5L1.5,9M6,12.5L12.5,12.5L14.5,10.5L14.5,7M8.5,1.3L10.7,3.5L8.5,5.7M7.5,10.3L5.3,12.5L7.5,14.7"
    val repeat = icon(line = TURN)
    val repeatOne = icon(line = TURN + "M7.2,7.2L8.3,6.4L8.3,9.8")
    val save = icon(line = ring(8f, 8f, 6.5f) + "M8,5L8,11M5,8L11,8")
    val saved = ImageVector.Builder("", 24.dp, 24.dp, 16f, 16f).apply {
        // A disc with the tick cut out.
        addPath(
            addPathNodes(ring(8f, 8f, 7.2f) + "M11.6,5L12.6,6L7.1,11.5L3.9,8.3L4.9,7.3L7.1,9.5z"),
            fill = ink, pathFillType = androidx.compose.ui.graphics.PathFillType.EvenOdd,
        )
    }.build()
    val search = icon(line = ring(7f, 7f, 4.8f) + "M10.6,10.6L14.2,14.2")
    val home = icon(line = "M2.5,7L8,2.2L13.5,7L13.5,13.6L9.8,13.6L9.8,9.6L6.2,9.6L6.2,13.6L2.5,13.6z")
    val library = icon(line = "M2.5,2.5L2.5,13.5M6,2.5L6,13.5M9.3,3L13.2,13.2")
    val settings = icon(
        line = ring(8f, 8f, 2.2f) + ring(8f, 8f, 5f) +
            "M13,8L15,8M1,8L3,8M8,1L8,3M8,13L8,15M11.5,4.5L12.9,3.1M3.1,12.9L4.5,11.5M4.5,4.5L3.1,3.1M12.9,12.9L11.5,11.5",
    )
    val back = icon(line = "M10,3L5,8L10,13")
    val down = icon(line = "M3,5.5L8,10.5L13,5.5")
    val album = icon(solid = ring(8f, 8f, 1.3f), line = ring(8f, 8f, 6.5f))
    val heart = icon("M8,13.4L2.4,7.9C-0.6,4.6 4.6,-0.2 8,4.2C11.4,-0.2 16.6,4.6 13.6,7.9z")
    val queue = icon(line = "M2,4L14,4M2,8L14,8M2,12L9,12")
    val speaker = icon(solid = ring(8f, 4.7f, 0.5f), line = "M5,1.5h6a1.5,1.5 0 0,1 1.5,1.5v10a1.5,1.5 0 0,1 -1.5,1.5h-6a1.5,1.5 0 0,1 -1.5,-1.5v-10a1.5,1.5 0 0,1 1.5,-1.5z" + ring(8f, 9.7f, 2f))
    val close = icon(line = "M4,4L12,12M12,4L4,12")
    val lyrics = icon(line = ring(10.8f, 5.2f, 3.2f) + "M7.9,5.9L2.2,12.4L3.6,13.8L10.1,8.1")
}
