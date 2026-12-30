# Building Hush

All of it needs [Rust](https://rustup.rs).

## Linux

```sh
cargo run --release
```

Building needs a C compiler and nothing else. Running needs X11 or Wayland with OpenGL.

## Windows

`./windows.sh` builds the Windows program on Linux and puts it in `dist/hush.exe`. It needs the MinGW-w64 compiler
(`pacman -S mingw-w64-gcc` or `apt install gcc-mingw-w64-x86-64`) and the Rust target
(`rustup target add x86_64-pc-windows-gnu`).

Put `hush.exe` in a new, empty folder and start it. Not in your downloads: Windows also loads libraries that lie next to a
program, and a web page could have put one there. It isn't signed, so Windows may show a warning the first time.

`packaging/windows.sh` also makes an installer, `dist/Hush-<version>-Setup.exe`, and needs NSIS for it
(`apt install nsis`). The installer needs no administrator rights and updates a Hush that is already there.

## Mac

`packaging/mac.sh` builds an app for Apple and Intel Macs, on a Mac, and puts it in `dist/Hush-<version>.dmg`.
It isn't signed by a developer that Apple knows.

## Android

`android/` holds the app: the same Rust core, with screens in Kotlin and Jetpack Compose. It is for 64-bit ARM phones
with Android 8 or newer. To build it you need JDK 17, the Android SDK (platform 37), the NDK and
`rustup target add aarch64-linux-android`:

```sh
cd android
export ANDROID_NDK_HOME=/path/to/ndk
./gradlew assembleRelease        # app/build/outputs/apk/release
./gradlew testDebugUnitTest      # walks through the app with made-up music, pictures land in app/build/shots
```

The APK is signed with the debug key of the computer that built it. To give it to others, sign it with a key of your own.

## Releases

`.github/workflows/release.yml` makes the installers for Windows and Mac on GitHub. It never
runs by itself for ordinary commits:

- **A tag** like `v0.2.0` makes a release with both installers and their SHA-256 sums. The tag has to be the version in
  `Cargo.toml`.
- **By hand** (Actions → Release → Run workflow) it builds and tries both, and keeps them with that run for a week.

Both first compare every library in `Cargo.lock` with the [RustSec](https://rustsec.org) database, and stop if one has a
known vulnerability. To do that here: `cargo install cargo-audit`, then `cargo audit`.

## What is where

| File | Role |
| --- | --- |
| `src/net.rs` | The only place that opens internet connections |
| `src/auth.rs`, `src/secret.rs` | Sign-in and where the session is kept |
| `src/cache.rs` | The encrypted lists and covers |
| `src/lyrics.rs` | Lyrics from LRCLIB |
| `src/update.rs` | Looking for a newer release, and installing it |
| `src/media.rs` | The media keys |
| `src/taskbar.rs`, `taskbar/` | The buttons below the preview on the Windows taskbar, and the calls to Windows for them and for the sound |
| `src/hearing.rs` | What the bars on the cover hear: how loud the notes are |
| `src/window.rs`, `src/tray.rs` | The window, and the icon that stays when it is closed |
| `src/instance.rs`, `src/startup.rs` | Running once, and starting with Windows |
| `packaging/` | The installers for Windows and Mac |
| `android/` | The Android app. `android/core` connects it to the code above |
| `src/api.rs`, `src/model.rs` | Spotify's Web API |
| `src/recent.rs`, `src/clock.rs` | What was played, from where and on which day |
| `src/requests.rs` | The list of recent requests, in memory only |
| `src/engine.rs` | Threads that do the waiting, so that the window never does |
| `src/soloist.rs` | Starts and controls Soloist |
| `src/ui.rs`, `src/ui/` | The window. `src/ui/motion.rs` moves pages in |
| `src/mock.rs` | A stand-in Spotify server for tests, the demo and screenshots. Not in normal builds |

## Tests

```sh
cargo test --features mock
cargo clippy --all-targets --features mock
cargo run --release --features mock --example shots -- pictures   # draws every screen to a folder
cargo run --release --example dump -- spotify-api.json            # saves all that Spotify tells about your account
```

The last one writes your playlists, your songs and what you played into that file. Don't share it.
