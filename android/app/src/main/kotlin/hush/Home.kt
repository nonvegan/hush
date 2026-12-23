package hush

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import uniffi.hush_android.Entry
import uniffi.hush_android.Listing
import uniffi.hush_android.Place
import uniffi.hush_android.PlaceKind

private const val TILES = 8
private val CARD = 136.dp

fun liked(count: Int?) = Place(PlaceKind.LIKED, "", "Liked Songs", "", null, count?.toULong())

@Composable
fun HomePage(hush: Hush, room: PaddingValues) {
    val p = LocalPalette.current
    val sections = listOf(
        Listing.Recent to "Recently played",
        Listing.Playlists to "Playlists",
        Listing.TopSongs to "Your top songs",
        Listing.TopArtists to "Your top artists",
        Listing.Albums to "Recently saved albums",
    )
    LaunchedEffect(Unit) {
        for ((list) in sections) hush.want(list)
        hush.want(Listing.Liked)
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = room) {
        item {
            Row(Modifier.fillMaxWidth().padding(start = EDGE, end = 4.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Line("Hush", Type.page, p.text, Modifier.weight(1f))
                Tap(Icons.settings, "Settings", size = 21.dp) { hush.go(Page.Settings) }
            }
        }
        item { Tiles(hush) }
        for ((list, title) in sections) item(title) { Section(hush, list, title) }
    }
}

/** What is played most, then the playlists until that is known. */
private fun favourites(hush: Hush): List<Place?> {
    fun places(list: Listing) = hush.rows(list).slots.mapNotNull { (it as? Entry.Place)?.place }.filter { it.id.isNotEmpty() }
    val recent = hush.rows(Listing.Recent)
    val waiting = recent.total == null && recent.trouble == null
    val all = (places(Listing.Often) + if (waiting) listOf() else places(Listing.Playlists))
        .distinctBy { it.kind to it.id }.take(TILES)
    // The room is kept, so that nothing jumps.
    return if (waiting) all + List(TILES - all.size) { null } else all
}

@Composable
private fun Tiles(hush: Hush) {
    val p = LocalPalette.current
    Column(Modifier.padding(horizontal = EDGE), Arrangement.spacedBy(8.dp)) {
        for (pair in favourites(hush).chunked(2)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (place in pair) {
                    val shape = Modifier.weight(1f).height(56.dp).clip(RoundedCornerShape(6.dp)).background(p.press)
                    if (place == null) {
                        Box(shape)
                    } else {
                        Row(shape.clickable { hush.visit(place) }, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                            PlaceArt(hush, place.copy(kind = place.kind.takeIf { it != PlaceKind.ARTIST } ?: PlaceKind.ALBUM), Size.Large, Modifier.size(56.dp), 0.dp)
                            Line(place.name, Type.strong, p.text, Modifier.weight(1f).padding(end = 6.dp), 2)
                            if (playing(hush, place)) Box(Modifier.padding(end = 8.dp)) { Bars(hush.now?.playing == true) }
                        }
                    }
                }
                if (pair.size == 1) Box(Modifier.weight(1f))
            }
        }
    }
}

@Composable
private fun Section(hush: Hush, list: Listing, title: String) {
    val p = LocalPalette.current
    val rows = hush.rows(list)
    if (rows.total == 0 && list != Listing.Playlists) return
    Column(Modifier.padding(top = 28.dp)) {
        Row(
            Modifier.fillMaxWidth().clickable(rows.trouble == null) { hush.go(Page.All(list, title)) }
                .padding(horizontal = EDGE, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Line(title, Type.section, p.text, Modifier.weight(1f))
            Line("Show all", Type.detail, p.dim)
        }
        if (rows.trouble != null && rows.slots.isEmpty()) return Trouble(hush, list, rows)
        LazyRow(
            Modifier.padding(top = 6.dp), contentPadding = PaddingValues(horizontal = EDGE),
            horizontalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            if (list == Listing.Playlists) item("liked") { PlaceCard(hush, liked(hush.rows(Listing.Liked).total), CARD) }
            val shown = if (rows.total == null) List<Entry?>(4) { null } else rows.slots.take(20)
            itemsIndexed(shown, { index, entry -> entry.key(index) }) { index, entry ->
                when (entry) {
                    is Entry.Place -> PlaceCard(hush, entry.place, CARD)
                    is Entry.Song -> SongCard(hush, entry.song, CARD) { hush.play(list, index) }
                    null -> Box(Modifier.size(CARD, CARD + 44.dp)) {
                        Box(Modifier.size(CARD).background(p.press, RoundedCornerShape(8.dp)))
                    }
                }
            }
        }
    }
}
