package hush

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import uniffi.hush_android.Entry
import uniffi.hush_android.Listing
import uniffi.hush_android.Named
import uniffi.hush_android.Place
import uniffi.hush_android.PlaceKind
import uniffi.hush_android.Song

val EDGE = 16.dp

/** Round only where the cover is, or the corners below would cut into the letters. */
private val CARD_SHAPE = RoundedCornerShape(topStart = 8.dp, topEnd = 8.dp)

@Composable
fun Line(text: String, style: TextStyle, color: Color, modifier: Modifier = Modifier, lines: Int = 1) =
    Text(text, modifier, color, style = style, maxLines = lines, overflow = TextOverflow.Ellipsis)

@Composable
fun Tap(icon: ImageVector, label: String, modifier: Modifier = Modifier, size: Dp = 24.dp, on: Boolean = true, onClick: () -> Unit) {
    val p = LocalPalette.current
    IconButton(onClick, modifier.size(48.dp)) {
        Icon(icon, label, Modifier.size(size), tint = if (on) p.text else p.dim)
    }
}

/** The round button that stands out. */
@Composable
fun PlayButton(playing: Boolean, size: Dp, onClick: () -> Unit) {
    val p = LocalPalette.current
    Box(
        Modifier.size(size).clip(CircleShape).background(p.text)
            .clickable(onClickLabel = null, onClick = onClick)
            .semantics { contentDescription = if (playing) "Pause" else "Play" },
        Alignment.Center,
    ) {
        Icon(if (playing) Icons.pause else Icons.play, null, Modifier.size(size * 0.42f), tint = p.back)
    }
}

fun minutes(ms: Long): String = (ms / 1000).let { "%d:%02d".format(it / 60, it % 60) }

fun about(place: Place): String {
    val count = place.count?.let { if (it == 1uL) "1 song" else "$it songs" }
    val kind = when (place.kind) {
        PlaceKind.ALBUM -> "Album"
        PlaceKind.ARTIST -> "Artist"
        PlaceKind.PLAYLIST -> "Playlist"
        PlaceKind.LIKED -> ""
    }
    return listOfNotNull(place.detail.ifEmpty { kind.ifEmpty { null } }, count).joinToString(" · ")
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun SongRow(hush: Hush, song: Song, art: Boolean, number: Int?, onClick: () -> Unit) {
    val p = LocalPalette.current
    val current = hush.now?.song?.uri == song.uri
    var menu by remember { mutableStateOf(false) }
    Box {
        Row(
            Modifier.fillMaxWidth()
                .combinedClickable(onLongClickLabel = "More", onLongClick = { menu = true }, onClick = onClick)
                .padding(horizontal = EDGE, vertical = 8.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            if (art) Art(hush.covers, song.cover, Size.Small, RoundedCornerShape(5.dp), Modifier.size(48.dp))
            if (number != null) {
                Box(Modifier.width(24.dp), Alignment.Center) {
                    if (current) Bars(hush.now?.playing == true) else Line("$number", Type.detail, p.dim)
                }
            }
            Column(Modifier.weight(1f)) {
                Line(song.name, Type.name, if (song.playable) p.text else p.dim)
                Line(song.by, Type.detail, p.dim)
            }
            if (current && number == null) Bars(hush.now?.playing == true)
            Line(minutes(song.ms.toLong()), Type.detail, p.dim)
        }
        SongMenu(hush, song, menu) { menu = false }
    }
}

@Composable
fun SongMenu(hush: Hush, song: Song, open: Boolean, close: () -> Unit) {
    @Composable
    fun choice(text: String, act: () -> Unit) = DropdownMenuItem({ Text(text) }, {
        close()
        act()
    })
    DropdownMenu(open, close) {
        choice("Add to queue") { hush.enqueue(song) }
        val saved = hush.saved[song.uri]
        choice(if (saved == true) "Remove from Liked Songs" else "Save to Liked Songs") { hush.save(song) }
        song.album?.let { album -> choice("Go to the album") { hush.visit(place(PlaceKind.ALBUM, album, song)) } }
        song.artists.firstOrNull()?.let { artist ->
            choice("Go to the artist") { hush.visit(place(PlaceKind.ARTIST, artist, null)) }
        }
    }
}

fun place(kind: PlaceKind, named: Named, song: Song?) =
    Place(kind, named.id, named.name, if (kind == PlaceKind.ALBUM) song?.by.orEmpty() else "", song?.cover, null)

@Composable
fun PlaceRow(hush: Hush, place: Place) {
    val p = LocalPalette.current
    Row(
        Modifier.fillMaxWidth().clickable { hush.visit(place) }.padding(horizontal = EDGE, vertical = 8.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        PlaceArt(hush, place, Size.Small, Modifier.size(56.dp))
        Column(Modifier.weight(1f)) {
            Line(place.name, Type.name, p.text)
            Line(about(place), Type.detail, p.dim)
        }
        if (playing(hush, place)) Bars(hush.now?.playing == true)
    }
}

@Composable
fun PlaceArt(hush: Hush, place: Place, size: Size, modifier: Modifier, corner: Dp = 6.dp) {
    val shape = if (place.kind == PlaceKind.ARTIST) CircleShape else RoundedCornerShape(corner)
    val empty = if (place.kind == PlaceKind.LIKED) Icons.heart else Icons.album
    val cover = place.cover ?: hush.portraits[place.id].takeIf { place.kind == PlaceKind.ARTIST }
    Art(hush.covers, cover, size, shape, modifier, empty)
}

fun playing(hush: Hush, place: Place) =
    hush.now?.context != null && hush.now?.context == Hush.context(Hush.listing(place))

@Composable
fun PlaceCard(hush: Hush, place: Place, width: Dp) {
    val p = LocalPalette.current
    Column(Modifier.width(width).clip(CARD_SHAPE).clickable { hush.visit(place) }) {
        PlaceArt(hush, place, Size.Large, Modifier.size(width), 8.dp)
        Spacer(Modifier.height(8.dp))
        Row(verticalAlignment = Alignment.CenterVertically) {
            Line(place.name, Type.strong, p.text, Modifier.weight(1f))
            if (playing(hush, place)) Bars(hush.now?.playing == true)
        }
        Line(about(place), Type.detail, p.dim)
    }
}

@Composable
fun SongCard(hush: Hush, song: Song, width: Dp, onClick: () -> Unit) {
    val p = LocalPalette.current
    Column(Modifier.width(width).clip(CARD_SHAPE).clickable(onClick = onClick)) {
        Art(hush.covers, song.cover, Size.Large, RoundedCornerShape(8.dp), Modifier.size(width))
        Spacer(Modifier.height(8.dp))
        Line(song.name, Type.strong, p.text)
        Line(song.by, Type.detail, p.dim)
    }
}

/** A row that isn't here yet. */
@Composable
fun Blank(art: Boolean) {
    val p = LocalPalette.current
    Row(Modifier.fillMaxWidth().padding(horizontal = EDGE, vertical = 8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        if (art) Box(Modifier.size(48.dp).background(p.press, RoundedCornerShape(5.dp)))
        Column(Modifier.height(if (art) 48.dp else 40.dp), Arrangement.SpaceEvenly) {
            Box(Modifier.width(170.dp).height(12.dp).background(p.press, RoundedCornerShape(4.dp)))
            Box(Modifier.width(110.dp).height(10.dp).background(p.press, RoundedCornerShape(4.dp)))
        }
    }
}

@Composable
fun Trouble(hush: Hush, list: Listing, rows: Rows) {
    val p = LocalPalette.current
    Column(Modifier.padding(EDGE), Arrangement.spacedBy(12.dp)) {
        Text(rows.trouble.orEmpty(), color = p.dim, style = Type.body)
        if (rows.permission) {
            Pill("Allow on Spotify's page") { hush.signIn(hush.settings.clientId) }
        } else {
            Pill("Try again") { hush.retry(list) }
        }
    }
}

@Composable
fun Pill(text: String, strong: Boolean = false, on: Boolean = true, onClick: () -> Unit) {
    val p = LocalPalette.current
    val back = if (strong && on) p.text else p.press
    Box(
        Modifier.height(48.dp).clip(CircleShape).background(back).clickable(on, onClick = onClick).padding(horizontal = 22.dp),
        Alignment.Center,
    ) {
        Text(text, color = if (!on) p.dim else if (strong) p.back else p.text, style = Type.strong)
    }
}

fun Entry?.key(index: Int): String = when (this) {
    is Entry.Song -> "$index ${song.uri}"
    is Entry.Place -> "$index ${place.kind} ${place.id}"
    null -> "$index"
}
