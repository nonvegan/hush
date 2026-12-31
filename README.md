<div align="center">

<img src="docs/logo.svg" alt="Hush logo: a wave, a smaller wave and a flat line" width="96">

# Hush

A quiet, fast Spotify player for Windows, Mac and Linux.

[Download](../../releases/latest) · [Set up](#set-up) · [Keys](#keys) · [Privacy](docs/privacy.md) · [Build it](docs/building.md)

</div>

![The home page of Hush](docs/hush.png)

Your library, search, the queue and what is playing. No recommendations, no podcasts, no pop-ups.

- **Fast.** A native program written in Rust, not a website in a window. Lists you have seen before open at once.
- **Your music first.** Home shows what you play most and what you played last, then your playlists and albums.
  Pin what you want at the top.
- **Your playlists, to change.** Add songs, remove them, drag them to another place, and make new playlists.
- **A page for every artist** with their songs and everything they released. Follow them there.
- **Your colour** for the play button and everything that is on, or the one of the cover.
- **Lyrics** that follow the song, if you turn them on.
- **Bars on the large cover** that move with the music, in a colour that goes with it, if you turn them on. They follow
  the sound on Windows, when the music plays on that computer.
- **Buttons on the taskbar** of Windows: like, previous, play and next, below the preview of the window.
- **A small window** that stays on top of your other programs, with the song and, if you like, the lyrics, in a quiet
  colour from the cover. Its controls appear under the pointer.
- **Plays anywhere.** Controls your phone, your speakers and the Spotify app. On a computer it can also play by itself,
  through [Soloist](https://developer.spotify.com/documentation/soloist), Spotify's own small player.
- **Works from the keyboard**, and follows your light or dark theme.
- **Private.** No analytics, no crash reports, no server of its own. Your session is in the system's keychain.

## Compared with the Spotify app

| | Hush 0.1.0 | Spotify 1.3.14 |
| --- | ---: | ---: |
| Start, until the window is there | **66 ms** | 696 ms |
| Memory, open and idle | **85 MB** | 632 MB |
| Processor, open and idle (of one core) | **0.1 %** | 2.7 % |
| Processes | **3** | 7 |
| Size on disk | **37 MB** | 454 MB |

Measured on 24 December 2026 on one computer: Windows 10 Pro, Ryzen 7 5700X3D, 32 GB. Both were signed in and nothing
played. The start is the middle of five, after one that doesn't count, and ends when the window appears, which can be
before everything in it has loaded. Idle is 30 seconds, half a minute after the start. Soloist is included for Hush.
Covers and other saved data are not part of the size. Other computers will give other numbers.

## Before you start

- You need **Spotify Premium**. Spotify requires it for the API and for Soloist.
- You need **your own Spotify developer app**. It is free and takes a few minutes, once.
- Hush is not made or endorsed by Spotify.

## Download

| | |
| --- | --- |
| **Windows** | `Hush-…-Setup.exe` from [Releases](../../releases/latest). Needs no administrator rights |
| **Mac** | `Hush-….dmg` from [Releases](../../releases/latest), for Apple and Intel |
| **Linux** | [Build it](docs/building.md#linux) |

The downloads aren't signed, so Windows and macOS warn the first time. On a Mac, open Hush once, then allow it in
System Settings → Privacy & Security. Each release lists SHA-256 sums to compare with.

For a newer version, click **Check for updates** in the settings. On Windows, Hush then updates itself. It can also look
once a day, if you turn that on.

The Windows version is the one in regular use. **The Mac version is new and barely tested**, so please
[report](../../issues) what doesn't work.

## Set up

1. Create an app on Spotify's [developer dashboard](https://developer.spotify.com/dashboard). Any name works. Choose
   **Web API**.
2. Give it this Redirect URI: `http://127.0.0.1:8989/callback`
3. Start Hush, paste the app's **Client ID** and sign in. The Client Secret is not needed.

The same app works for Hush on all your devices.

### Play on this computer (optional)

Without this, Hush controls Spotify on your other devices. With it, this computer is one of them.

1. On Windows, tick **Soloist** in the installer, which then downloads it from Spotify. Or do it yourself:
   [download it](https://developer.spotify.com/documentation/soloist/reference/downloads-and-updates) and unpack it into
   `%LOCALAPPDATA%\Programs\Soloist`, on Mac and Linux into `~/.local/bin`. Hush opens that folder for you in Settings →
   Playback.
2. Create a Soloist API key on the [dashboard](https://developer.spotify.com/dashboard/soloist). Keep it somewhere safe:
   making a new one stops Soloist on every computer that uses the old one.
3. In Settings → Playback, turn on **Play on this computer** and paste the key.
4. Once only: in a Spotify app on the same network, open the device list and choose **Hush** with the name of
   this computer, as in "Hush (desk)".

It doesn't connect? See [Help](docs/help.md).

### Closing and removing it

On Windows, closing the window leaves Hush as an icon next to the clock, so that it opens at once. Click the icon to open
it, or right-click it for play, next, previous and quit. While only the icon is there, Hush asks Spotify just once an hour
what was played last. Settings → General changes this, and can start Hush together with Windows. On Linux, closing the
window quits Hush.

On a Mac, clicking the red close button or pressing `Cmd W` hides Hush and keeps music playing. Click Hush in the Dock
to bring it back. Press `Cmd Q` to quit. To start Hush hidden when you sign in, turn on Settings → General → Start at login.

To remove Hush, sign out in Settings first. That deletes your session, the lists and the covers. Then uninstall it
like any other program.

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
| `Alt ↑` `Alt ↓` | Move the chosen song in a playlist of yours |
| `Delete` | Remove the chosen song from a playlist of yours |
| `Ctrl Z` | Take the last change to a playlist back |
| `N` | Large cover with what comes next, and back |
| `K` | Lyrics, and back. There, `↑` `↓` go to the line before or after |
| `P` | Small window that stays on top of others, and back |
| `Alt Home` | Home |
| `Backspace`, `Alt ←` or mouse button 4 | Go back |
| `Alt →` or mouse button 5 | Go forward |
| `Ctrl R` | Reload |
| `Ctrl ,` | Settings |
| `Ctrl Q` | Quit, also when closing the window would keep the icon |

On a Mac it is `Cmd` instead of `Ctrl`. Right-click anything for more, such as "Pin to top".

## Privacy and security

- Hush talks to Spotify over HTTPS, and to nobody else unless you let it. If you turn on lyrics, [LRCLIB](https://lrclib.net) is asked for
  the songs whose lyrics you open.
- You sign in on Spotify's own page. Hush never sees your password.
- The session is in the system's keychain. Lists and covers are kept encrypted, for at most 30 days.
- Signing out deletes the session, the lists and the covers.

[Everything it contacts, stores and can't protect against](docs/privacy.md)

## What Spotify doesn't allow

- **Its own playlists and mixes**, such as Discover Weekly, can be played, but other apps can't list their songs.
- **Your history** ends after 50 songs. Hush remembers up to 1,000 songs for 30 days, so "Recently played" gets better
  with time. What you played while Hush wasn't running can be missing.
- **The eight tiles** of Spotify's own home page aren't available. Hush works out its own from what you play.
- **How often a song was played** isn't available, and neither are an artist's most played songs, biography and similar
  artists. The page of an artist shows the songs that a search finds first, and everything they released.
- **Its lyrics** aren't available either. They come from LRCLIB, which doesn't have every song.
- **Requests are limited** for personal apps. Hush loads only what you look at, and says so when it has to wait.

Can't find something? Paste its Spotify link into the search field.

## Build it

With Rust installed, on Linux:

```sh
cargo run --release
```

[Building for Windows and Mac, tests, and what is where](docs/building.md)

Spotify's [developer policy](https://developer.spotify.com/policy) limits what may be distributed. Read it before
giving your own version to others.

## License

[MIT](LICENSE)
