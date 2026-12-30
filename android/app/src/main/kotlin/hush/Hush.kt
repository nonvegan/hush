package hush

import android.app.Application
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.hush_android.*

/** One list of Spotify's, as far as it is here. */
class Rows {
    val slots = mutableStateListOf<Entry?>()
    var total by mutableStateOf<Int?>(null)
    var trouble by mutableStateOf<String?>(null)
    var permission by mutableStateOf(false)

    /** The parts that were asked for. */
    val asked = mutableSetOf<Int>()
    var since = 0L
}

sealed interface Page {
    data object Home : Page
    data object Search : Page
    data object Library : Page
    data object Settings : Page

    /** A list with its own page. */
    data class Of(val list: Listing, val place: Place) : Page

    /** All of a section of the home page. */
    data class All(val list: Listing, val title: String) : Page
}

sealed interface Stage {
    data object Waiting : Stage
    data class Welcome(val link: String? = null, val trouble: String? = null) : Stage
    data object Open : Stage
}

enum class Part { Cover, Lyrics, Queue }

/** Everything the app knows, and everything it can do. The screens only read and call. */
class Hush(app: Application, keychain: Keychain) : AndroidViewModel(app) {
    @Suppress("unused") // Android makes it with this one.
    constructor(app: Application) : this(app, Keys(app))

    private val core = Core(File(app.noBackupFilesDir, "hush").path, keychain)
    val covers = CoverStore(core)

    var stage by mutableStateOf<Stage>(Stage.Waiting)
        private set
    val pages = mutableStateListOf<Page>(Page.Home)
    var now by mutableStateOf<Playing?>(null)
        private set

    /** When `now` was true, on the clock that never jumps. */
    private var since = 0L
    var open by mutableStateOf(false)
    var part by mutableStateOf(Part.Cover)
    var players by mutableStateOf<List<Player>?>(null)
        private set
    var picking by mutableStateOf(false)
    val saved = mutableStateMapOf<String, Boolean>()

    /** Pictures of artists that were opened from a song, which only knows their names. */
    val portraits = mutableStateMapOf<String, Cover>()
    var words by mutableStateOf<Pair<String, Words>?>(null)
        private set
    var settings by mutableStateOf(core.settings())
        private set
    var query by mutableStateOf("")
        private set

    /** What was searched for, a moment after the typing stopped. */
    var sought by mutableStateOf("")
        private set
    var notice by mutableStateOf<String?>(null)
    var link by mutableStateOf<String?>(null)
        private set

    /** Counts up when a sign-in is done, to bring the app back in front of the browser. */
    var arrivals by mutableIntStateOf(0)
        private set

    private val lists = mutableStateMapOf<Listing, Rows>()
    private var typing: Job? = null
    private var settling: Job? = null

    /** What to play once there is something to play on. */
    private var wanted: Order? = null

    init {
        viewModelScope.launch {
            while (isActive) {
                withContext(Dispatchers.IO) { core.next(1000u) }?.let(::take)
            }
        }
        if (settings.clientId.isEmpty()) stage = Stage.Welcome() else core.resume()
    }

    override fun onCleared() = core.close()

    private fun take(event: Event) {
        when (event) {
            is Event.SignInLink -> {
                link = event.url
                stage = Stage.Welcome(link = event.url)
            }
            is Event.SignInFailed -> stage = Stage.Welcome(trouble = event.why)
            is Event.SignedIn -> {
                if (link != null) arrivals++
                link = null
                forget()
                stage = Stage.Open
            }
            is Event.SignedOut -> {
                val trouble = if (stage == Stage.Open) "Spotify ended the session. Please sign in again." else null
                forget()
                stage = Stage.Welcome(trouble = trouble)
            }
            is Event.Rows -> fill(event)
            is Event.RowsFailed -> lists[event.list]?.let {
                it.trouble = event.why
                it.permission = event.permission
                it.asked.remove(event.offset.toInt())
            }
            is Event.Now -> hear(event.now)
            is Event.Players -> players = event.players
            is Event.PickPlayer -> picking = true
            is Event.Saved -> {
                saved[event.uri] = event.saved
                if (event.trouble != null) notice = event.trouble else lists.remove(Listing.Liked)
            }
            is Event.Queued -> notice = "Added to the queue"
            is Event.Lyrics -> words = event.uri to event.words
            is Event.Portrait -> portraits[event.id] = event.cover
            is Event.Problem -> notice = event.why
        }
    }

    private fun forget() {
        lists.clear()
        saved.clear()
        portraits.clear()
        now = null
        words = null
        players = null
        wanted = null
        open = false
        part = Part.Cover
        query = ""
        sought = ""
        pages.clear()
        pages.add(Page.Home)
        covers.clear()
    }

    private fun fill(event: Event.Rows) {
        val rows = lists.getOrPut(event.list, ::Rows)
        val total = event.total.toInt()
        // What was kept never replaces what Spotify said.
        if (event.old && rows.total != null) return
        rows.total = total
        rows.trouble = null
        rows.permission = false
        while (rows.slots.size > total) rows.slots.removeAt(rows.slots.lastIndex)
        if (rows.slots.size < total) rows.slots.addAll(List(total - rows.slots.size) { null })
        event.rows.forEachIndexed { index, entry ->
            val at = event.offset.toInt() + index
            if (at < total && rows.slots[at] != entry) rows.slots[at] = entry
        }
        if (event.offset == 0uL && !event.old) rows.since = SystemClock.elapsedRealtime()
    }

    private fun hear(news: Playing) {
        val before = now?.song?.uri
        now = news
        since = SystemClock.elapsedRealtime()
        val song = news.song ?: return
        if (news.playing) wanted = null
        if (song.uri == before) return
        if (song.uri !in saved && song.playable) core.askSaved(song.uri)
        if (part == Part.Lyrics) wantLyrics()
        settle()
    }

    /** Spotify needs a moment until the queue and the last songs are right. */
    private fun settle() {
        settling?.cancel()
        settling = viewModelScope.launch {
            delay(1500)
            renew(Listing.Queue)
            delay(1500)
            renew(Listing.Recent)
        }
    }

    /** Where the song is now, in milliseconds. */
    fun position(): Long {
        val now = now ?: return 0
        val moved = if (now.playing) SystemClock.elapsedRealtime() - since else 0
        return (now.ms.toLong() + moved).coerceAtMost(now.song?.ms?.toLong() ?: Long.MAX_VALUE)
    }

    /** The list, and asks for its first rows if it is new. */
    fun rows(list: Listing): Rows = lists[list] ?: Rows()

    fun want(list: Listing, index: Int = 0) {
        val rows = lists.getOrPut(list, ::Rows)
        val page = core.page(list).toInt()
        val start = index - index % page
        if (index < rows.slots.size && rows.slots[index] != null && rows.since > 0) return
        if (rows.asked.add(start)) core.load(source(list), start.toULong())
    }

    /** These come with one answer, and only one of them has to be asked for. */
    private fun source(list: Listing) = if (list == Listing.Often) Listing.Recent else list

    fun retry(list: Listing) {
        lists[list]?.apply {
            trouble = null
            asked.clear()
        }
        want(list)
    }

    private fun renew(list: Listing) {
        val rows = lists[list] ?: return
        rows.asked.clear()
        rows.asked.add(0)
        core.load(list, 0u)
    }

    fun seen(yes: Boolean) {
        core.seen(yes)
        if (!yes || stage != Stage.Open) return
        val old = SystemClock.elapsedRealtime() - 5 * 60_000
        for (list in listOf(Listing.Recent, Listing.Playlists, Listing.Albums, Listing.Queue)) {
            if (lists[list]?.let { it.since in 1 until old } == true) renew(list)
        }
        if (picking) core.order(Order.FindPlayers)
    }

    fun signIn(id: String) = core.signIn(id).also { settings = core.settings() }

    fun cancelSignIn() {
        core.cancelSignIn()
        link = null
        stage = Stage.Welcome()
    }

    fun signOut() {
        core.signOut()
        forget()
        stage = Stage.Welcome()
    }

    fun setLyrics(on: Boolean) {
        core.setLyrics(on)
        settings = core.settings()
        if (on) wantLyrics() else words = null
    }

    fun setKeep(on: Boolean) {
        core.setKeep(on)
        settings = core.settings()
    }

    fun type(text: String) {
        query = text
        typing?.cancel()
        typing = viewModelScope.launch {
            if (text.isNotBlank()) delay(300)
            sought = text.trim()
            if (sought.isNotEmpty()) want(Listing.SearchSongs(sought))
        }
    }

    // Going places

    fun go(page: Page) {
        open = false
        if (pages.last() != page) pages.add(page)
    }

    fun tab(page: Page) {
        open = false
        pages.clear()
        pages.add(Page.Home)
        if (page != Page.Home) pages.add(page)
    }

    fun visit(place: Place) {
        if (place.id.isEmpty() && place.kind != PlaceKind.LIKED) return
        if (place.kind == PlaceKind.ARTIST && place.cover == null && place.id !in portraits) core.portrait(place.id)
        go(Page.Of(listing(place), place))
    }

    /** False if there is nothing to go back to. */
    fun back(): Boolean {
        when {
            open && part != Part.Cover -> part = Part.Cover
            open -> open = false
            pages.size > 1 -> pages.removeAt(pages.lastIndex)
            else -> return false
        }
        return true
    }

    fun show(which: Part) {
        part = if (part == which) Part.Cover else which
        if (part == Part.Lyrics) wantLyrics()
        if (part == Part.Queue) want(Listing.Queue)
    }

    private fun wantLyrics() {
        val song = now?.song ?: return
        if (settings.lyrics && words?.first != song.uri) {
            words = null
            core.lyrics(song)
        }
    }

    // Playing

    private fun start(order: Order, song: Song?, context: String?) {
        wanted = order
        song?.let { hear((now ?: Nothing).copy(song = it, playing = true, ms = 0u, context = context)) }
        wanted = order
        core.order(order)
    }

    fun play(list: Listing, index: Int) {
        val rows = lists[list] ?: return
        val song = (rows.slots.getOrNull(index) as? Entry.Song)?.song ?: return
        if (!song.playable) {
            notice = "Spotify can't play this one here."
            return
        }
        when (list) {
            is Listing.Queue -> {
                hear((now ?: Nothing).copy(song = song, playing = true, ms = 0u))
                repeat(index + 1) { rows.slots.removeAt(0) }
                rows.total = rows.slots.size
                core.order(Order.Skip((index + 1).toUInt()))
            }
            is Listing.Playlist, is Listing.Album -> start(Order.PlayList(list, song), song, context(list))
            else -> {
                val loaded = rows.slots.drop(index).take(100).takeWhile { it != null }
                val songs = loaded.mapNotNull { (it as? Entry.Song)?.song?.takeIf(Song::playable)?.uri }
                val next = index + loaded.size
                val more = next.toULong().takeIf { list == Listing.Liked && next < rows.slots.size }
                start(Order.PlaySongs(songs, song.album?.id, more), song, null)
            }
        }
    }

    /** Plays all of it, or goes on with it. */
    fun play(place: Place) {
        val list = listing(place)
        if (now?.context != null && now?.context == context(list)) return toggle()
        if (list == Listing.Liked) {
            if (rows(list).slots.firstOrNull() != null) play(list, 0) else want(list)
        } else {
            start(Order.PlayList(list, null), null, context(list))
        }
    }

    fun toggle() {
        val was = now ?: return
        val at = position()
        now = was.copy(playing = !was.playing, ms = at.toULong())
        since = SystemClock.elapsedRealtime()
        core.order(if (was.playing) Order.Pause else Order.Resume)
    }

    fun next() = core.order(Order.Next)

    fun previous() = core.order(Order.Previous)

    fun seek(ms: Long) {
        now = now?.copy(ms = ms.toULong())
        since = SystemClock.elapsedRealtime()
        core.order(Order.Seek(ms.toULong()))
    }

    fun shuffle() {
        val was = now ?: return
        now = was.copy(shuffle = !was.shuffle, ms = position().toULong())
        since = SystemClock.elapsedRealtime()
        core.order(Order.Shuffle(!was.shuffle))
        settle()
    }

    fun repeat() {
        val was = now ?: return
        val next = when (was.repeat) {
            Repeat.OFF -> Repeat.ALL
            Repeat.ALL -> Repeat.ONE
            Repeat.ONE -> Repeat.OFF
        }
        now = was.copy(repeat = next, ms = position().toULong())
        since = SystemClock.elapsedRealtime()
        core.order(Order.Repeat(next))
    }

    fun save(song: Song) {
        val saved = !(this.saved[song.uri] ?: false)
        this.saved[song.uri] = saved
        core.save(song.uri, saved)
    }

    fun enqueue(song: Song) {
        core.order(Order.Enqueue(song.uri))
        settle()
    }

    fun findPlayers() {
        players = null
        picking = true
        core.order(Order.FindPlayers)
    }

    fun moveTo(player: Player) {
        picking = false
        core.order(Order.MoveTo(player.id))
        // It was asked for when there was nothing to play it on.
        val order = wanted ?: return
        viewModelScope.launch {
            delay(700)
            core.order(order)
        }
    }

    companion object {
        private val Nothing = Playing(null, false, 0u, false, Repeat.OFF, null, null)

        fun listing(place: Place): Listing = when (place.kind) {
            PlaceKind.ALBUM -> Listing.Album(place.id)
            PlaceKind.ARTIST -> Listing.Artist(place.id)
            PlaceKind.PLAYLIST -> Listing.Playlist(place.id)
            PlaceKind.LIKED -> Listing.Liked
        }

        fun context(list: Listing): String? = when (list) {
            is Listing.Album -> "spotify:album:${list.id}"
            is Listing.Artist -> "spotify:artist:${list.id}"
            is Listing.Playlist -> "spotify:playlist:${list.id}"
            else -> null
        }
    }
}
