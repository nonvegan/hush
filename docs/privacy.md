# Privacy and security

## What it contacts

With lyrics turned off, only Spotify, always over HTTPS: `accounts.spotify.com`, `api.spotify.com`, `open.spotify.com`
and its picture servers (`*.scdn.co`, `*.spotifycdn.com`). The list is fixed in `src/net.rs`, and redirects are not
followed. There are no analytics and no crash reports. Pictures, and the names of Spotify's own mixes (from
`open.spotify.com`), are requested without your token.

If you turn on lyrics, `lrclib.net` gets the name, artist, album and length of each song whose lyrics you open, and sees
your IP address, but nothing about your account. If you turn on Soloist, that program makes its own connections to
Spotify, and shows this computer in Spotify's list of devices and on your network as "Hush" with the computer's name, as in
"Hush (desk)". If you tick it in the Windows installer, the installer downloads it from `soloist-builds.spotifycdn.com`.
Spotify publishes no checksum for it, so nothing but the secure connection shows that the file is the right one.

On Windows, Hush tells the system the title, artist and album of what plays, because the media keys need that. Windows
shows them next to its volume control and can show them on the lock screen, and other programs of yours can read them.

Hush looks for a newer version only when you click "Check for updates", or if you turn on "Look for updates" in the
settings: then it asks `github.com` after the start and once a day. GitHub sees your IP address and that it is Hush that
asks, but nothing about you or your music. On Windows, "Update" downloads the installer from GitHub
(`release-assets.githubusercontent.com` or `objects.githubusercontent.com`) and compares it with the checksum in the same
release before running it. That shows that the download is complete and is the released file. The files aren't signed, so
you trust this project's GitHub account, just as when you download Hush yourself.

## What it can do with your account

Read and change playback, read and change your saved music, read and change your playlists, see which artists
you follow and follow others, read what you played last (at most 50 songs) and what you play most. It does not ask for
your email address. Playlists and the artists you follow change only when you change them.

If you signed in with a version that couldn't change playlists or follow artists, Hush asks before it
sends you to Spotify for that permission, and everything else works without it.

## What it stores

| What | Where |
| --- | --- |
| Session (a refresh token) | The system keychain. Without one: `~/.config/hush/session`, readable only by you, not encrypted |
| Lists you opened, what you played (the last 1,000 songs) and from where (the last 50 places) and covers you saw, encrypted, up to 100 MB, for at most 30 days | `~/.cache/hush/library`, with the key in the system keychain. Without a keychain nothing is kept |
| Settings: Client ID, appearance, what is turned on, the names and covers of what you pinned, and a fingerprint of your account (a SHA-256 of its id) | `~/.config/hush/settings.json` |
| Soloist's own key, session, last volume and encrypted songs, up to 1 GB, if turned on | `~/.local/share/hush/soloist`, `~/.cache/hush/soloist` |

On Windows the keychain is the Credential Manager, the settings are in `%APPDATA%\hush`, and Soloist's files are in
`%LOCALAPPDATA%\hush`.

If you turn on the bars that move with the music, Hush on Windows listens to what Soloist plays while the large cover is
shown and this computer plays. If Windows can't give it that alone, it listens to everything the computer plays, but never
to a microphone. It keeps the last moment of it in memory to draw the bars, and never saves it or sends it anywhere.

The fingerprint is there so that Hush notices when somebody else signs in. Then what you pinned, the encrypted store and
Soloist's folders are deleted first, as they are when Spotify doesn't say who it is. The fingerprint doesn't contain your
name or id, but who knows your id can check whether it is yours. It goes when you sign out.

If the keychain stops working while Hush runs, the session goes to the file instead. Settings always shows where it is, or
that it could not be stored.

Hush never writes down what you search for or the lyrics you open. What you played is only in the encrypted store,
except for what you pin to the top of the home page, which is in the settings until you unpin it or sign out.
Settings turns that store off and deletes it. Signing out removes it too, together with the
session and Soloist's folders. To also cancel the access on Spotify's side, remove the app on
[your account page](https://www.spotify.com/account/apps/).

## How sign-in works

In your browser, on Spotify's page, with PKCE. The answer comes back to a port that is open only
on this computer and only while you sign in, and it is refused unless it carries the random value Hush sent.

## What it can't protect against

- Spotify sees what you play, as with any Spotify app.
- If `HTTPS_PROXY` is set, that proxy sees which servers Hush talks to, but not what is said.
- A program that already runs as your user can do most of what you can, including reading the session file.
- While Soloist runs, other programs on this computer can control its playback and see what is playing. Its local
  connection has no password, and it doesn't keep web pages out either. So that no page finds it, Hush has it listen on
  a random one of the 16 million addresses of this computer, on a random port. A Mac has only the usual address, and
  there a page could find the port by trying them all.

## What is open on your computer

Hush listens on a random port of `127.0.0.1`, so that starting it a second time opens the window that is already there. That
one needs a password, which is in a file only you can read, and it understands two words: open and quit.

## The code

The code of Hush has no `unsafe` blocks (`#![forbid(unsafe_code)]`), apart from a small part next to it: `taskbar/` calls
Windows for the buttons on the taskbar, for the name in the volume mixer and for the sound that the bars on the cover follow,
and never sees anything from the internet.
