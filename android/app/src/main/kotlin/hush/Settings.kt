package hush

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.background
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp

const val DASHBOARD = "https://developer.spotify.com/dashboard"
const val REDIRECT = "http://127.0.0.1:8989/callback"

private val Id = Regex("[0-9a-fA-F]{32}")

@Composable
fun Choice(text: String, on: Boolean, onClick: () -> Unit) {
    val p = LocalPalette.current
    Box(Modifier.heightIn(min = 48.dp).clickable(role = Role.Tab, onClick = onClick), Alignment.Center) {
        Text(text, color = if (on) p.text else p.dim, style = Type.strong)
    }
}

@Composable
fun WelcomePage(hush: Hush, stage: Stage.Welcome, room: PaddingValues, browse: (String) -> Unit, copy: (String) -> Unit) {
    val p = LocalPalette.current
    var id by rememberSaveable { mutableStateOf(hush.settings.clientId) }
    val dim = @Composable { text: String -> Text(text, color = p.dim, style = Type.body) }
    Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 480.dp).padding(24.dp, 32.dp), Arrangement.spacedBy(10.dp)) {
            Text("Hush", color = p.text, style = Type.page)
            dim("A quiet remote for Spotify. The Spotify app plays the music, Hush shows it without the noise.")
            if (stage.link != null) {
                Text("Finish signing in in your browser.", Modifier.padding(top = 24.dp), p.text, style = Type.section)
                dim("If the page keeps loading at the end, just come back here.")
                Row(Modifier.padding(top = 8.dp), Arrangement.spacedBy(8.dp)) {
                    Pill("Open the page again", true) { browse(stage.link) }
                    Pill("Cancel", onClick = hush::cancelSignIn)
                }
                return@Column
            }
            Step("1.  Create an app on Spotify's developer dashboard")
            dim("Already done for Hush on the computer? Use the same one. If not: any name works, and choose Web API. You need Premium.")
            Pill("Open the dashboard") { browse(DASHBOARD) }
            Step("2.  Give the app this Redirect URI")
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Text(REDIRECT, Modifier.weight(1f), p.text, style = Type.detail)
                Pill("Copy") { copy(REDIRECT) }
            }
            Step("3.  Paste the app's Client ID")
            BasicTextField(
                id, { id = it.trim().take(64) }, singleLine = true, textStyle = Type.body.copy(color = p.text),
                cursorBrush = SolidColor(p.text), keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
                decorationBox = { field ->
                    Box(Modifier.fillMaxWidth().background(p.press, RoundedCornerShape(10.dp)).padding(14.dp)) {
                        if (id.isEmpty()) Text("32 letters and digits", color = p.dim, style = Type.body)
                        field()
                    }
                },
            )
            if (stage.trouble != null) {
                Text(stage.trouble, color = p.text, style = Type.body)
            } else if (id.isNotEmpty() && !Id.matches(id)) {
                dim("A Client ID has exactly 32 characters, 0–9 and a–f.")
            }
            Pill("Sign in", true, Id.matches(id)) { hush.signIn(id.lowercase()) }
            dim("You sign in on Spotify's own page. Hush never sees your password, and it doesn't need the Client Secret.")
        }
    }
}

@Composable
private fun Step(text: String) = Text(text, Modifier.padding(top = 20.dp), LocalPalette.current.text, style = Type.name)

@Composable
fun SettingsPage(hush: Hush, room: PaddingValues, browse: (String) -> Unit) {
    val p = LocalPalette.current
    var leaving by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize()) {
        Top(hush, "", room)
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = room.calculateBottomPadding())) {
            Text("Settings", Modifier.padding(EDGE, 4.dp, EDGE, 12.dp), p.text, style = Type.page)
            Option("Lyrics from LRCLIB", "Sends the title, artist, album and length of the song while lyrics are open.", hush.settings.lyrics, hush::setLyrics)
            Option("Keep lists and covers", "Encrypted, only on this phone. The next start is faster. Turning it off deletes them.", hush.settings.keep, hush::setKeep)
            Action("Your Spotify account page", "Where you can take back what you allowed Hush.") { browse("https://www.spotify.com/account/apps/") }
            Action("Sign out", "Removes the session and everything that is kept on this phone.") { leaving = true }
        }
    }
    if (leaving) {
        AlertDialog(
            { leaving = false },
            { TextButton({ hush.signOut() }) { Text("Sign out") } },
            dismissButton = { TextButton({ leaving = false }) { Text("Cancel") } },
            title = { Text("Sign out?") },
            containerColor = p.side,
        )
    }
}

@Composable
private fun Option(title: String, about: String, on: Boolean, change: (Boolean) -> Unit) {
    val p = LocalPalette.current
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Switch) { change(!on) }.padding(horizontal = EDGE, vertical = 14.dp),
        Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, color = p.text, style = Type.name)
            Text(about, color = p.dim, style = Type.detail)
        }
        Switch(on, null, colors = SwitchDefaults.colors(checkedThumbColor = p.back, checkedTrackColor = p.text, uncheckedThumbColor = p.dim, uncheckedTrackColor = p.press, uncheckedBorderColor = p.rail))
    }
}

@Composable
private fun Action(title: String, about: String, act: () -> Unit) {
    val p = LocalPalette.current
    Column(Modifier.fillMaxWidth().clickable(onClick = act).padding(horizontal = EDGE, vertical = 14.dp)) {
        Text(title, color = p.text, style = Type.name)
        Text(about, color = p.dim, style = Type.detail)
    }
}
