package hush

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

/** The same greys as on the desktop. Colour only ever comes from covers. */
class Palette(
    val back: Color,
    val side: Color,
    val line: Color,
    val press: Color,
    val text: Color,
    val dim: Color,
    val rail: Color,
)

private fun grey(v: Int) = Color(v, v, v)

private val Dark = Palette(grey(0x17), grey(0x11), grey(0x28), grey(0x24), grey(0xee), grey(0xa3), grey(0x4a))
private val Light = Palette(grey(0xff), grey(0xf6), grey(0xe4), grey(0xec), grey(0x18), grey(0x5a), grey(0xc4))

val LocalPalette = staticCompositionLocalOf { Dark }

object Type {
    val page = TextStyle(fontSize = 28.sp, fontWeight = FontWeight.Bold, lineHeight = 34.sp)
    val section = TextStyle(fontSize = 20.sp, fontWeight = FontWeight.Bold, lineHeight = 26.sp)
    val name = TextStyle(fontSize = 16.sp, fontWeight = FontWeight.Medium, lineHeight = 21.sp)
    val strong = TextStyle(fontSize = 14.sp, fontWeight = FontWeight.SemiBold, lineHeight = 18.sp)
    val detail = TextStyle(fontSize = 13.sp, lineHeight = 18.sp)
    val body = TextStyle(fontSize = 15.sp, lineHeight = 22.sp)
}

@Composable
fun Look(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val p = if (dark) Dark else Light
    val base = if (dark) darkColorScheme() else lightColorScheme()
    val scheme = base.copy(
        primary = p.text, onPrimary = p.back, background = p.back, onBackground = p.text,
        surface = p.back, onSurface = p.text, onSurfaceVariant = p.dim, surfaceContainerLow = p.back,
        surfaceContainer = p.side, surfaceContainerHigh = p.press, surfaceContainerHighest = p.press,
        outline = p.rail, outlineVariant = p.line, secondaryContainer = p.press, onSecondaryContainer = p.text,
    )
    CompositionLocalProvider(LocalPalette provides p) { MaterialTheme(scheme, content = content) }
}

/** False if Android's animations are turned off. */
val LocalMoves = staticCompositionLocalOf { true }
