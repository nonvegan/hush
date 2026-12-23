package hush

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.shape.RoundedCornerShape
import kotlinx.coroutines.delay

class MainActivity : ComponentActivity() {
    private val hush by viewModels<Hush>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val moves = Settings.Global.getFloat(contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f
        setContent {
            Look {
                CompositionLocalProvider(LocalMoves provides moves) { Everything(hush, ::browse, ::copy, ::spotify) }
                LaunchedEffect(hush.link) { hush.link?.let(::browse) }
                LaunchedEffect(hush.arrivals) {
                    // Signed in: closes the browser that lies on top.
                    if (hush.arrivals > 0) {
                        startActivity(Intent(this@MainActivity, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP))
                    }
                }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        hush.seen(true)
    }

    override fun onStop() {
        super.onStop()
        hush.seen(false)
    }

    /** In a browser tab that belongs to Hush, so that Android doesn't put Hush to sleep meanwhile. */
    private fun browse(url: String) {
        val tab = Intent(Intent.ACTION_VIEW, Uri.parse(url)).putExtras(Bundle().apply { putBinder("android.support.customtabs.extra.SESSION", null) })
        try {
            startActivity(tab)
        } catch (_: ActivityNotFoundException) {
            hush.notice = "No browser was found."
        }
    }

    private fun copy(text: String) {
        getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Hush", text))
        hush.notice = "Copied"
    }

    private fun spotify() {
        val app = packageManager.getLaunchIntentForPackage("com.spotify.music")
        if (app == null) hush.notice = "Spotify isn't installed on this phone." else startActivity(app)
    }
}

@Composable
fun Everything(hush: Hush, browse: (String) -> Unit, copy: (String) -> Unit, spotify: () -> Unit) {
    val p = LocalPalette.current
    val safe = WindowInsets.safeDrawing.asPaddingValues()
    Box(Modifier.fillMaxSize().background(p.back)) {
        when (val stage = hush.stage) {
            is Stage.Waiting -> {}
            is Stage.Welcome -> WelcomePage(hush, stage, safe, browse, copy)
            is Stage.Open -> Open(hush, safe, browse, spotify)
        }
        Notice(hush)
    }
}

@Composable
private fun Open(hush: Hush, safe: PaddingValues, browse: (String) -> Unit, spotify: () -> Unit) {
    val p = LocalPalette.current
    BackHandler(hush.open || hush.pages.size > 1) { hush.back() }
    val top = PaddingValues(top = safe.calculateTopPadding(), bottom = 16.dp)
    Column(Modifier.fillMaxSize()) {
        Box(Modifier.weight(1f)) {
            val kept = rememberSaveableStateHolder()
            val page = hush.pages.last()
            kept.SaveableStateProvider("${hush.pages.size} $page") {
                when (page) {
                    is Page.Home -> HomePage(hush, top)
                    is Page.Search -> SearchPage(hush, top)
                    is Page.Library -> LibraryPage(hush, top)
                    is Page.Settings -> SettingsPage(hush, top, browse)
                    is Page.Of -> ListPage(hush, page, top)
                    is Page.All -> AllPage(hush, page, top)
                }
            }
        }
        MiniPlayer(hush)
        Row(Modifier.fillMaxWidth().background(p.side).navigationBarsPadding()) {
            val home = hush.pages.getOrNull(1)
            for ((page, icon, name) in listOf(
                Triple(Page.Home, Icons.home, "Home"),
                Triple(Page.Search, Icons.search, "Search"),
                Triple(Page.Library, Icons.library, "Library"),
            )) {
                val on = if (page == Page.Home) home != Page.Search && home != Page.Library else home == page
                Column(
                    Modifier.weight(1f).height(58.dp).clickable(role = Role.Tab) { hush.tab(page) },
                    Arrangement.Center, Alignment.CenterHorizontally,
                ) {
                    Icon(icon, null, Modifier.size(22.dp), tint = if (on) p.text else p.dim)
                    Text(name, Modifier.padding(top = 3.dp), if (on) p.text else p.dim, style = Type.detail.copy(fontSize = androidx.compose.ui.unit.TextUnit(11f, androidx.compose.ui.unit.TextUnitType.Sp)))
                }
            }
        }
    }
    AnimatedVisibility(hush.open, enter = slideInVertically { it }, exit = slideOutVertically { it }) { PlayerPage(hush, safe) }
    if (hush.picking) Devices(hush, spotify)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Devices(hush: Hush, spotify: () -> Unit) {
    val p = LocalPalette.current
    ModalBottomSheet({ hush.picking = false }, containerColor = p.side) {
        Column(Modifier.padding(bottom = 24.dp).navigationBarsPadding()) {
            Text("Play on", Modifier.padding(EDGE, 0.dp, EDGE, 8.dp), p.text, style = Type.section)
            val players = hush.players
            if (players == null) Text("Looking…", Modifier.padding(EDGE), p.dim, style = Type.body)
            for (player in players.orEmpty()) {
                Row(
                    Modifier.fillMaxWidth().clickable { hush.moveTo(player) }.padding(horizontal = EDGE, vertical = 12.dp),
                    Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
                ) {
                    Icon(Icons.speaker, null, Modifier.size(22.dp), tint = p.dim)
                    Column(Modifier.weight(1f)) {
                        Line(player.name, Type.name, p.text)
                        Line(player.kind, Type.detail, p.dim)
                    }
                    if (player.active) Bars(hush.now?.playing == true)
                }
            }
            Text(
                "Not here? The Spotify app has to be open on a device before it can play. Open it, then come back.",
                Modifier.padding(EDGE, 8.dp), p.dim, style = Type.detail,
            )
            Box(Modifier.padding(horizontal = EDGE)) { Pill("Open Spotify on this phone", players?.isEmpty() == true, onClick = spotify) }
        }
    }
}

@Composable
private fun Notice(hush: Hush) {
    val p = LocalPalette.current
    val words = hush.notice
    LaunchedEffect(words) {
        if (words != null) {
            delay(4000)
            hush.notice = null
        }
    }
    AnimatedVisibility(words != null, Modifier.fillMaxWidth().statusBarsPadding(), fadeIn(), fadeOut()) {
        Box(Modifier.fillMaxWidth().padding(16.dp), Alignment.TopCenter) {
            Text(
                words.orEmpty(),
                Modifier.background(p.text, RoundedCornerShape(10.dp)).padding(16.dp, 12.dp).semantics { liveRegion = LiveRegionMode.Polite },
                p.back, style = Type.strong,
            )
        }
    }
}
