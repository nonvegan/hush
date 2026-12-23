package hush

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import uniffi.hush_android.Entry
import uniffi.hush_android.Listing
import uniffi.hush_android.Place
import uniffi.hush_android.PlaceKind

/** The rows of a list, which are asked for when they come into sight. */
fun LazyListScope.rows(hush: Hush, list: Listing, rows: Rows, art: Boolean, number: Boolean) {
    if (rows.total == null) {
        if (rows.trouble != null) item { Trouble(hush, list, rows) } else items(10) { Blank(art) }
        return
    }
    items(rows.slots.size, { rows.slots.getOrNull(it).key(it) }) { index ->
        when (val entry = rows.slots.getOrNull(index)) {
            is Entry.Song -> SongRow(hush, entry.song, art, (index + 1).takeIf { number }) { hush.play(list, index) }
            is Entry.Place -> PlaceRow(hush, entry.place)
            null -> {
                LaunchedEffect(list, index) { hush.want(list, index) }
                Blank(art)
            }
        }
    }
}

@Composable
private fun Empty(text: String) {
    Text(
        text, Modifier.fillMaxWidth().padding(horizontal = 32.dp, vertical = 48.dp),
        LocalPalette.current.dim, style = Type.body, textAlign = TextAlign.Center,
    )
}

/** An album, a playlist, an artist or the liked songs. */
@Composable
fun ListPage(hush: Hush, page: Page.Of, room: PaddingValues) {
    val p = LocalPalette.current
    val (list, place) = page
    val rows = hush.rows(list)
    LaunchedEffect(list) { hush.want(list) }
    val state = rememberLazyListState()
    val scrolled by remember { derivedStateOf { state.firstVisibleItemIndex > 0 } }
    Column(Modifier.fillMaxSize()) {
        Top(hush, if (scrolled) place.name else "", room)
        LazyColumn(Modifier.fillMaxSize(), state, PaddingValues(bottom = room.calculateBottomPadding())) {
            item { Head(hush, list, place, rows) }
            val album = place.kind == PlaceKind.ALBUM
            rows(hush, list, rows, art = !album, number = album)
            if (rows.total == 0) item { Empty("Nothing here. Spotify doesn't let other apps list its own playlists, but they can be played.") }
        }
    }
}

@Composable
fun Top(hush: Hush, title: String, room: PaddingValues) {
    Row(
        Modifier.fillMaxWidth().padding(top = room.calculateTopPadding(), start = 4.dp, end = EDGE),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Tap(Icons.back, "Back", size = 22.dp) { hush.back() }
        Line(title, Type.name, LocalPalette.current.text, Modifier.weight(1f))
    }
}

@Composable
private fun Head(hush: Hush, list: Listing, place: Place, rows: Rows) {
    val p = LocalPalette.current
    Column(Modifier.fillMaxWidth().padding(horizontal = EDGE), Arrangement.spacedBy(4.dp)) {
        PlaceArt(hush, place, Size.Full, Modifier.align(Alignment.CenterHorizontally).size(208.dp), 10.dp)
        Row(Modifier.padding(top = 20.dp, bottom = 12.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Line(place.name, Type.page, p.text, lines = 2)
                val count = rows.total?.takeIf { place.kind != PlaceKind.ARTIST }?.toULong() ?: place.count
                Line(about(place.copy(count = count)), Type.detail, p.dim)
            }
            // Spotify lists an artist's albums, not songs to play one after another.
            if (place.kind != PlaceKind.ARTIST) {
                val current = playing(hush, place)
                PlayButton(current && hush.now?.playing == true, 56.dp) { hush.play(place) }
            }
        }
    }
}

/** All of a section of the home page. */
@Composable
fun AllPage(hush: Hush, page: Page.All, room: PaddingValues) {
    LaunchedEffect(page.list) { hush.want(page.list) }
    Column(Modifier.fillMaxSize()) {
        Top(hush, "", room)
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = room.calculateBottomPadding())) {
            item { Line(page.title, Type.page, LocalPalette.current.text, Modifier.padding(EDGE, 4.dp, EDGE, 12.dp)) }
            rows(hush, page.list, hush.rows(page.list), art = true, number = false)
        }
    }
}

@Composable
fun LibraryPage(hush: Hush, room: PaddingValues) {
    val p = LocalPalette.current
    var tab by rememberSaveable { mutableIntStateOf(0) }
    val list = if (tab == 0) Listing.Playlists else Listing.Albums
    LaunchedEffect(list) {
        hush.want(list)
        hush.want(Listing.Liked)
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = room) {
        item { Line("Library", Type.page, p.text, Modifier.padding(EDGE, 12.dp, EDGE, 10.dp)) }
        item {
            Row(Modifier.padding(horizontal = EDGE, vertical = 6.dp), Arrangement.spacedBy(8.dp)) {
                Pill("Playlists", tab == 0) { tab = 0 }
                Pill("Albums", tab == 1) { tab = 1 }
            }
        }
        if (tab == 0) item { PlaceRow(hush, liked(hush.rows(Listing.Liked).total)) }
        val rows = hush.rows(list)
        rows(hush, list, rows, art = true, number = false)
        if (rows.total == 0 && tab == 1) item { Empty("Albums that you save on Spotify appear here.") }
    }
}

@Composable
fun SearchPage(hush: Hush, room: PaddingValues) {
    val p = LocalPalette.current
    val focus = remember { FocusRequester() }
    val away = LocalFocusManager.current
    LaunchedEffect(Unit) { if (hush.query.isEmpty()) focus.requestFocus() }
    var tab by rememberSaveable { mutableIntStateOf(0) }
    Column(Modifier.fillMaxSize().padding(top = room.calculateTopPadding())) {
        Row(
            Modifier.padding(EDGE, 12.dp, EDGE, 8.dp).fillMaxWidth().background(p.press, CircleShape).padding(start = 16.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            Icon(Icons.search, null, Modifier.size(20.dp), tint = p.dim)
            BasicTextField(
                hush.query, hush::type, Modifier.weight(1f).padding(vertical = 14.dp).focusRequester(focus),
                singleLine = true, textStyle = Type.name.copy(color = p.text), cursorBrush = SolidColor(p.text),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions { away.clearFocus() },
                decorationBox = { field ->
                    Box {
                        if (hush.query.isEmpty()) Line("Songs, albums, artists or a link", Type.name, p.dim)
                        field()
                    }
                },
            )
            if (hush.query.isNotEmpty()) Tap(Icons.close, "Clear", size = 18.dp) { hush.type("") } else Box(Modifier.size(48.dp))
        }
        val words = hush.sought
        if (words.isEmpty()) return@Column
        val lists = listOf(
            "Songs" to Listing.SearchSongs(words), "Albums" to Listing.SearchAlbums(words),
            "Artists" to Listing.SearchArtists(words), "Playlists" to Listing.SearchPlaylists(words),
        )
        Row(Modifier.padding(horizontal = EDGE), Arrangement.spacedBy(20.dp)) {
            lists.forEachIndexed { index, (name) -> Choice(name, tab == index) { tab = index } }
        }
        val list = lists[tab].second
        val rows = hush.rows(list)
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 6.dp, bottom = room.calculateBottomPadding())) {
            rows(hush, list, rows, art = true, number = false)
            if (rows.total == 0) item { Empty("Nothing found.") }
        }
    }
}
