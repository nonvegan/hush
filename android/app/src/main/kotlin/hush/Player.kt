package hush

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import uniffi.hush_android.Listing
import uniffi.hush_android.Playing
import uniffi.hush_android.PlaceKind
import uniffi.hush_android.Repeat
import uniffi.hush_android.Song
import uniffi.hush_android.Words

/** Where the song is, looked at again twice a second. */
@Composable
private fun position(hush: Hush, every: Long = 500): Long = produceState(hush.position(), hush.now) {
    while (true) {
        value = hush.position()
        if (hush.now?.playing != true) break
        delay(every)
    }
}.value

/** What plays, above the tabs. */
@Composable
fun MiniPlayer(hush: Hush) {
    val p = LocalPalette.current
    val now = hush.now ?: return
    val song = now.song ?: return
    Column(Modifier.fillMaxWidth().background(p.side).clickable(onClickLabel = "Open the player") { hush.open = true }) {
        val share = position(hush).toFloat() / song.ms.toLong().coerceAtLeast(1)
        Box(Modifier.fillMaxWidth().height(2.dp).background(p.line)) {
            Box(Modifier.fillMaxWidth(share.coerceIn(0f, 1f)).fillMaxHeight().background(p.text))
        }
        Row(Modifier.padding(start = 10.dp, end = 4.dp, top = 7.dp, bottom = 7.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Art(hush.covers, song.cover, Size.Small, RoundedCornerShape(5.dp), Modifier.size(44.dp))
            Column(Modifier.weight(1f)) {
                Line(song.name, Type.strong, p.text)
                Line(listOfNotNull(song.by, now.device).joinToString(" · "), Type.detail, p.dim)
            }
            Tap(if (now.playing) Icons.pause else Icons.play, if (now.playing) "Pause" else "Play", onClick = hush::toggle)
            Tap(Icons.next, "Next", onClick = hush::next)
        }
    }
}

@Composable
fun PlayerPage(hush: Hush, room: PaddingValues) {
    val p = LocalPalette.current
    val now = hush.now ?: return
    val song = now.song ?: return
    BoxWithConstraints(Modifier.fillMaxSize().background(p.back).clickable(false) {}.padding(room)) {
        if (maxWidth > maxHeight) {
            Row(Modifier.fillMaxSize().padding(end = 8.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                Box(Modifier.fillMaxHeight().weight(1f), Alignment.Center) { Middle(hush, song) }
                Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) { Controls(hush, now, song) }
            }
        } else {
            Column(Modifier.fillMaxSize()) {
                Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Tap(Icons.down, "Close the player", size = 22.dp) { hush.open = false }
                }
                Box(Modifier.fillMaxWidth().weight(1f), Alignment.Center) { Middle(hush, song) }
                Controls(hush, now, song)
            }
        }
    }
}

@Composable
private fun Middle(hush: Hush, song: Song) {
    when (hush.part) {
        Part.Cover -> BoxWithConstraints(Modifier.padding(horizontal = 24.dp, vertical = 8.dp), Alignment.Center) {
            Art(hush.covers, song.cover, Size.Full, RoundedCornerShape(12.dp), Modifier.size(minOf(maxWidth, maxHeight)))
        }
        Part.Lyrics -> Lyrics(hush, song)
        Part.Queue -> {
            val rows = hush.rows(Listing.Queue)
            LazyColumn(Modifier.fillMaxSize()) {
                item { Line("Next up", Type.section, LocalPalette.current.text, Modifier.padding(EDGE, 4.dp, EDGE, 8.dp)) }
                rows(hush, Listing.Queue, rows, art = true, number = false)
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Controls(hush: Hush, now: Playing, song: Song) {
    val p = LocalPalette.current
    Column(Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Line(song.name, Type.page.copy(fontSize = 24.sp, lineHeight = 30.sp), p.text, Modifier.clickable(song.album != null) {
                    song.album?.let { hush.visit(place(PlaceKind.ALBUM, it, song)) }
                })
                Line(song.by, Type.name.copy(fontWeight = FontWeight.Normal), p.dim, Modifier.clickable(song.artists.isNotEmpty()) {
                    song.artists.firstOrNull()?.let { hush.visit(place(PlaceKind.ARTIST, it, null)) }
                })
            }
            val saved = hush.saved[song.uri] == true
            if (song.playable) {
                Tap(if (saved) Icons.saved else Icons.save, if (saved) "Remove from Liked Songs" else "Save to Liked Songs", Modifier.offset(x = 11.dp), 26.dp) { hush.save(song) }
            }
        }
        val length = song.ms.toLong().coerceAtLeast(1)
        val at = position(hush)
        var held by remember(song.uri) { mutableStateOf<Float?>(null) }
        val shown = held ?: (at.toFloat() / length).coerceIn(0f, 1f)
        val colors = SliderDefaults.colors(p.text, p.text, p.text, p.rail, p.rail)
        Slider(
            shown, { held = it }, Modifier.wider(7.dp).height(36.dp).semantics { contentDescription = "Position in the song" },
            onValueChangeFinished = {
                held?.let { hush.seek((it * length).toLong()) }
                held = null
            },
            thumb = { Box(Modifier.size(14.dp).background(p.text, RoundedCornerShape(7.dp))) },
            track = {
                Box(Modifier.fillMaxWidth().height(4.dp).clip(RoundedCornerShape(2.dp)).background(p.rail)) {
                    Box(Modifier.fillMaxWidth(it.value).fillMaxHeight().background(p.text))
                }
            },
            colors = colors,
        )
        Row {
            Line(minutes((shown * length).toLong()), Type.detail, p.dim, Modifier.weight(1f))
            Line(minutes(length), Type.detail, p.dim)
        }
        Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            Tap(Icons.shuffle, if (now.shuffle) "Shuffle is on" else "Shuffle is off", Modifier.offset(x = (-12).dp), on = now.shuffle, onClick = hush::shuffle)
            Tap(Icons.previous, "Previous", size = 28.dp, onClick = hush::previous)
            PlayButton(now.playing, 72.dp, hush::toggle)
            Tap(Icons.next, "Next", size = 28.dp, onClick = hush::next)
            Tap(
                if (now.repeat == Repeat.ONE) Icons.repeatOne else Icons.repeat,
                when (now.repeat) {
                    Repeat.OFF -> "Repeat is off"
                    Repeat.ALL -> "Repeats the list"
                    Repeat.ONE -> "Repeats the song"
                },
                Modifier.offset(x = 12.dp), on = now.repeat != Repeat.OFF, onClick = hush::repeat,
            )
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) {
                Row(
                    Modifier.height(48.dp).clickable(onClickLabel = "Choose where to play") { hush.findPlayers() },
                    Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
                ) {
                    Icon(Icons.speaker, null, Modifier.size(20.dp), tint = p.dim)
                    Line(now.device ?: "Devices", Type.detail, p.dim)
                }
            }
            Tap(Icons.lyrics, "Lyrics", Modifier.offset(x = 13.dp), 21.dp, hush.part == Part.Lyrics) { hush.show(Part.Lyrics) }
            Tap(Icons.queue, "Next up", Modifier.offset(x = 13.dp), 21.dp, hush.part == Part.Queue) { hush.show(Part.Queue) }
        }
    }
}

/** The slider keeps room for half its handle at both ends. This lines it up with the text. */
private fun Modifier.wider(by: Dp) = layout { inner, room ->
    val placed = inner.measure(room.copy(minWidth = room.maxWidth + 2 * by.roundToPx(), maxWidth = room.maxWidth + 2 * by.roundToPx()))
    layout(room.maxWidth, placed.height) { placed.place(-by.roundToPx(), 0) }
}

@Composable
private fun Lyrics(hush: Hush, song: Song) {
    val p = LocalPalette.current
    val quiet = @Composable { text: String -> Text(text, Modifier.padding(32.dp), p.dim, style = Type.body, textAlign = TextAlign.Center) }
    if (!hush.settings.lyrics) return Offer(hush)
    val words = hush.words?.takeIf { it.first == song.uri }?.second ?: return quiet("Looking for the lyrics…")
    when (words) {
        is Words.Timed -> {
            val at = position(hush, 100)
            val line = words.lines.indexOfLast { it.ms.toLong() <= at + 150 }
            val state = rememberLazyListState()
            BoxWithConstraints(Modifier.fillMaxSize()) {
                val middle = maxHeight / 3
                LaunchedEffect(line) { if (!state.isScrollInProgress) state.animateScrollToItem(line.coerceAtLeast(0)) }
                LazyColumn(Modifier.fillMaxSize(), state, PaddingValues(24.dp, middle)) {
                    itemsIndexed(words.lines) { index, it ->
                        val strength by animateFloatAsState(if (index == line) 1f else 0.42f, label = "line")
                        Text(
                            it.words.ifEmpty { "♪" },
                            Modifier.fillMaxWidth().clickable { hush.seek(it.ms.toLong()) }.padding(vertical = 8.dp),
                            p.text.copy(alpha = strength), style = TextStyle(fontSize = 24.sp, lineHeight = 31.sp, fontWeight = FontWeight.Bold),
                        )
                    }
                }
            }
        }
        is Words.Plain -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(24.dp)) {
            itemsIndexed(words.lines) { _, it -> Text(it, Modifier.padding(vertical = 3.dp), p.text, style = Type.name) }
        }
        is Words.Instrumental -> quiet("This one has no words.")
        is Words.Unknown -> quiet("LRCLIB has no lyrics for this one.")
        is Words.Failed -> quiet(words.why)
    }
}

@Composable
private fun Offer(hush: Hush) {
    val p = LocalPalette.current
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(24.dp), Arrangement.spacedBy(12.dp)) {
        Text("Show lyrics?", color = p.text, style = Type.section)
        for (words in listOf(
            "Spotify doesn't give Hush any lyrics, so they come from LRCLIB, a free and open collection.",
            "While this view is open, Hush sends LRCLIB the title, artist, album and length of each song that plays. Like any website, LRCLIB also sees your internet address. It learns nothing about your Spotify account.",
        )) Text(words, color = p.dim, style = Type.body)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Pill("Show lyrics", true) { hush.setLyrics(true) }
            Pill("Not now") { hush.part = Part.Cover }
        }
    }
}
