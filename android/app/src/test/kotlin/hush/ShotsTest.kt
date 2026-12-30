package hush

import android.app.Application
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.hasSetTextAction
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import uniffi.hush_android.Keychain

/** Android's keystore isn't there in a test. */
class Loose(session: String?) : Keychain {
    private val kept = mutableMapOf<String, String>().apply { session?.let { put("spotify-session", it) } }

    override fun get(name: String) = synchronized(kept) { kept[name] }

    override fun set(name: String, value: String) = synchronized(kept) { kept[name] = value; true }

    override fun remove(name: String) { synchronized(kept) { kept.remove(name) } }
}

/** The whole app against the stand-in for Spotify. Pictures of it land in build/shots. */
@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w400dp-h860dp-night-xhdpi")
class ShotsTest {
    @get:Rule
    val screen = createComposeRule()

    private lateinit var hush: Hush

    private fun open(session: String?) {
        val app = ApplicationProvider.getApplicationContext<Application>()
        java.io.File(app.noBackupFilesDir, "hush/config").mkdirs()
        if (session != null) {
            java.io.File(app.noBackupFilesDir, "hush/config/settings.json").writeText("""{"client_id":"${"0".repeat(32)}"}""")
        }
        hush = Hush(app, Loose(session))
        screen.setContent { Look(isSystemInDarkTheme()) { Everything(hush, {}, {}, {}) } }
    }

    private fun wait(what: () -> Boolean) {
        val end = System.nanoTime() + 15_000_000_000
        while (!what()) {
            check(System.nanoTime() < end) { "This never happened." }
            Thread.sleep(20)
            // Also tells the screens about what was changed from here.
            screen.waitForIdle()
        }
    }

    private fun shot(name: String) {
        // Covers come from other threads.
        repeat(30) {
            Thread.sleep(20)
            screen.waitForIdle()
        }
        screen.onRoot().captureRoboImage("build/shots/$name.png")
    }

    @Test
    fun welcome() {
        open(null)
        wait { hush.stage is Stage.Welcome }
        shot("welcome")
    }

    @Test
    fun aRoundThroughTheApp() = round("dark")

    @Test
    @Config(qualifiers = "w400dp-h860dp-notnight-xhdpi")
    fun aRoundInTheLight() = round("light")

    @Test
    @Config(qualifiers = "w800dp-h360dp-land-night-xhdpi")
    fun onItsSide() {
        open("refresh-1")
        wait { hush.stage == Stage.Open && hush.now?.song != null }
        shot("side-home")
        hush.open = true
        shot("side-player")
    }

    @Test
    fun inLargeLetters() {
        RuntimeEnvironment.setFontScale(1.6f)
        open("refresh-1")
        wait { hush.stage == Stage.Open && hush.now?.song != null }
        shot("large-home")
        hush.open = true
        shot("large-player")
    }

    private fun round(look: String) {
        open("refresh-1")
        wait { hush.stage == Stage.Open && hush.now?.song != null }
        screen.waitUntilAtLeastOneExists(hasText("Recently played"), 10_000)
        wait { hush.rows(uniffi.hush_android.Listing.Playlists).total != null }
        shot("$look-home")
        hush.tab(Page.Library)
        shot("$look-library")
        val place = hush.rows(uniffi.hush_android.Listing.Playlists).slots.first() as uniffi.hush_android.Entry.Place
        hush.visit(place.place)
        wait { hush.rows(Hush.listing(place.place)).total != null }
        shot("$look-playlist")
        val song = hush.rows(Hush.listing(place.place)).slots[2] as uniffi.hush_android.Entry.Song
        val artist = song.song.artists.first()
        hush.visit(place(uniffi.hush_android.PlaceKind.ARTIST, artist, null))
        wait { artist.id in hush.portraits }
        shot("$look-artist")
        assertTrue(hush.back())
        hush.play(Hush.listing(place.place), 2)
        wait { hush.now?.playing == true }
        assertEquals("spotify:playlist:${place.place.id}", hush.now?.context)
        hush.open = true
        shot("$look-player")
        hush.show(Part.Queue)
        wait { hush.rows(uniffi.hush_android.Listing.Queue).total != null }
        shot("$look-queue")
        hush.show(Part.Lyrics)
        shot("$look-offer")
        hush.setLyrics(true)
        wait { hush.words != null }
        shot("$look-lyrics")
        assertTrue(hush.back() && hush.back())
        hush.tab(Page.Search)
        screen.waitForIdle()
        screen.onNode(hasSetTextAction()).performTextInput("rain")
        screen.mainClock.advanceTimeBy(400)
        wait { hush.sought == "rain" && hush.rows(uniffi.hush_android.Listing.SearchSongs("rain")).total != null }
        shot("$look-search")
        hush.findPlayers()
        wait { hush.players != null }
        shot("$look-devices")
        hush.picking = false
        hush.go(Page.Settings)
        shot("$look-settings")
    }
}
