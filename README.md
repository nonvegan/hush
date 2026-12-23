<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/logo-dark.svg">
  <img src="docs/logo-light.svg" alt="Hush logo: a wave, a smaller wave and a flat line" width="96">
</picture>

# Hush

A quiet, fast Spotify player for the desktop, written in Rust.

</div>

Your library, search, the queue and playback.
The home page is your own playlists and albums. No recommendations, no podcasts, no pop-ups.

![Hush showing a playlist from its made-up demo library](docs/hush.png)

Hush controls any Spotify device you have (phone, speaker, the Spotify app). It can also play on the computer itself,
through [Soloist](https://developer.spotify.com/documentation/soloist), Spotify's own small player.

It is meant for personal use with your own Spotify developer app. It is not made or endorsed by Spotify.

## Set up

You need Spotify Premium: Spotify requires it for the API and for Soloist.

1. Create an app on the [developer dashboard](https://developer.spotify.com/dashboard) and choose **Web API**.
2. Give it this Redirect URI: `http://127.0.0.1:8989/callback`
3. Run Hush, paste the app's **Client ID** and sign in. The Client Secret is not needed.

```sh
cargo run --release
```

On Linux, building needs a C compiler and nothing else. Running needs X11 or Wayland with OpenGL.

### Windows

`./windows.sh` builds the Windows program on Linux and puts it in `dist/hush.exe`. It needs the MinGW-w64 compiler
(`pacman -S mingw-w64-gcc` or `apt install gcc-mingw-w64-x86-64`) and the Rust target
(`rustup target add x86_64-pc-windows-gnu`).

`install-hush.ps1` finds that file, next to the script or in `~/Projects/hush` inside WSL, copies it to
`%LOCALAPPDATA%\Programs\Hush`, adds shortcuts and starts it. Run it again for an update. `hush.exe` also works alone,
from any folder. It isn't signed, so Windows may show a warning the first time.

Closing the window leaves Hush running as an icon next to the clock, so that it opens at once. Click the icon to open it,
or right-click it for play, next, previous and quit. While only the icon is there, Hush draws nothing and asks Spotify
nothing. The installer also lets Hush start together with Windows, as that icon. Settings → General changes both.

The icons in the title bar, on the taskbar and next to the clock are black in the dark theme and white in the light one.

To remove Hush: sign out in Settings, turn off its start with Windows, quit it, and delete that folder and the shortcuts.

### If something is slow

Settings → Help lists the latest requests with their answer and how long they took. `hush --timing` prints the same
while it runs, on Windows `hush.exe --timing 2> hush.log` in a Command Prompt. Neither says what you play, search for or
own, so the list is safe to share.

### Play on this computer (optional)

1. Download [Soloist](https://developer.spotify.com/documentation/soloist/reference/downloads-and-updates) and unpack it
   into `~/.local/bin`, on Windows into `%LOCALAPPDATA%\Programs\Soloist`. Settings opens that folder when you click its
   name. Any folder on your `PATH` works too.
2. Create a Soloist API key on the [dashboard](https://developer.spotify.com/dashboard/soloist).
3. In Hush, open Settings → This computer, choose **Turn on** and paste the key.
4. Once only: in a Spotify app on the same network, open the device list and choose **Hush**.

If Spotify stays at "Connecting to Hush", look at Settings → This computer. It says when Soloist couldn't sign in, and why:

- **It couldn't reach Spotify.** The key is fine. A VPN, an antivirus program or IPv6 that is on but doesn't work can
  cause this. On Windows, `check-spotify.ps1` looks for the reason and `fix-ipv6.ps1` turns IPv6 off and on.
- **Spotify refused it.** The key is probably a wrong one: it must be the key from the Soloist page, which starts with
  `spak_`, not your app's Client ID or Client Secret.

If nothing happens at all, try your phone, because Spotify's computer app sometimes doesn't finish connecting.

Spotify makes each Soloist download stop working after 90 days. Hush says so when that happens.

## Try it without an account

```sh
cargo run --release --features mock --example demo
```

This opens the real window with a made-up library. It makes no sound and contacts nothing outside the computer.

## Keys

| Key | Does |
| --- | --- |
| `Space` | Play or pause |
| `Ctrl K` or `/` | Search |
| `↑` `↓` `Enter` | Choose a song and play it, or open an album |
| `←` `→` | Back or forward 5 seconds. Among covers: the one beside it |
| `Ctrl ←` `Ctrl →` | Previous or next song |
| `Ctrl ↑` `Ctrl ↓`, `M` | Volume, mute |
| `L` | Save or remove the current song |
| `Q` | Add the chosen song to the queue |
| `S`, `R` | Shuffle, repeat |
| `N` | Show or hide what is playing and what comes next |
| `Ctrl B` | Library with names, or covers only |
| `K` | Lyrics. There, `↑` `↓` go to the line before or after |
| `Alt Home` | Home |
| `Backspace` or `Alt ←` | Go back |
| `Ctrl R` | Reload |
| `Ctrl ,` | Settings |
| `Ctrl Q` | Quit, also when closing the window would keep the icon |

## Privacy and security

**What it contacts.** With lyrics turned off, only `accounts.spotify.com`, `api.spotify.com` and Spotify's picture
servers (`*.scdn.co`, `*.spotifycdn.com`), always over HTTPS. The list is fixed in `src/net.rs`, and redirects are not
followed. There are no analytics, crash reports or update checks. Pictures are requested without your token. If you turn
on lyrics, `lrclib.net` gets the name, artist, album and length of each song whose lyrics you open, and sees your IP
address, but nothing about your account. If you turn on Soloist, that program makes its own connections to Spotify.

**What it can do with your account.** Read and change playback, read and change your saved music, read your playlists.
It does not ask for your email address, your listening history or permission to edit playlists.

**What it stores.**

| What | Where |
| --- | --- |
| Session (a refresh token) | The system keychain. Without one: `~/.config/hush/session`, readable only by you, not encrypted |
| Lists you opened and covers you saw, encrypted, up to 100 MB, for at most 30 days | `~/.cache/hush/library`, with the key in the system keychain. Without a keychain nothing is kept |
| Settings: Client ID, appearance, which columns are shown, what is turned on | `~/.config/hush/settings.json` |
| Soloist's own key, session and encrypted songs, up to 1 GB, if turned on | `~/.local/share/hush/soloist`, `~/.cache/hush/soloist` |

On Windows the keychain is the Credential Manager, the settings are in `%APPDATA%\hush`, and Soloist's files are in
`%LOCALAPPDATA%\hush`.

Hush never writes down what you play or search for, or the lyrics you open. The covers of songs you played are among the
encrypted ones. Settings → General turns that store off and deletes it. Signing out removes it too, together with the
session and Soloist's folders. To also cancel the access on Spotify's side, remove the app on
[your account page](https://www.spotify.com/account/apps/).

**How sign-in works.** In your browser, on Spotify's page, with PKCE. The answer comes back to a port that is open only
on this computer and only while you sign in, and it is refused unless it carries the random value Hush sent.

**What it can't protect against.**

- Spotify sees what you play, as with any Spotify app.
- A program that already runs as your user can do most of what you can, including reading the session file.
- While Soloist runs, other programs on this computer can control its playback and see what is playing. Its local
  connection has no password. Hush can only ask for a random port on the loopback address.

Hush itself also listens on such a port, so that starting it a second time opens the window that is already there. That
one needs a password, which is in a file only you can read, and it understands two words: open and quit.

The code has no `unsafe` blocks of its own (`#![forbid(unsafe_code)]`).

## Limits

- Spotify limits how many requests personal apps may make and doesn't publish the number. Hush loads only the rows you
  look at and asks nothing while its window is hidden. If the limit is reached, it says so and waits.
- The home page can't show what you played recently: that would need permission to read your listening history.
- Lists from last time are shown at once and replaced when Spotify answers, usually within a second.
- Lyrics come from LRCLIB, because Spotify doesn't give its own to other apps. Some songs have none there. Removing the
  voice from a song isn't possible: Hush never gets to touch the sound.
- Spotify's own playlists, such as Discover Weekly, can't be opened by personal apps.
- Keyboard media keys don't work yet.
- Spotify's [developer policy](https://developer.spotify.com/policy) limits what may be distributed. Read it before
  giving Hush to others.

## Inside

| File | Role |
| --- | --- |
| `src/net.rs` | The only place that opens internet connections |
| `src/auth.rs`, `src/secret.rs` | Sign-in and where the session is kept |
| `src/cache.rs` | The encrypted lists and covers |
| `src/lyrics.rs` | Lyrics from LRCLIB |
| `src/window.rs`, `src/tray.rs` | The window, and the icon that stays when it is closed |
| `src/instance.rs`, `src/startup.rs` | Running once, and starting with Windows |
| `src/api.rs`, `src/model.rs` | Spotify's Web API |
| `src/requests.rs` | The list of recent requests, in memory only |
| `src/engine.rs` | Threads that do the waiting, so that the window never does |
| `src/soloist.rs` | Starts and controls Soloist |
| `src/ui.rs`, `src/ui/` | The window |
| `src/mock.rs` | A stand-in Spotify server for tests, the demo and screenshots. Not in normal builds |

```sh
cargo test --features mock
cargo clippy --all-targets --features mock
cargo run --release --features mock --example shots -- pictures   # draws every screen to a folder
```
