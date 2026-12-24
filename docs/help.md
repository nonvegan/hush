# Help

## Spotify stays at "Connecting to Hush"

Look at Settings → This computer. It says when Soloist couldn't sign in, and why:

- **It couldn't reach Spotify.** The key is fine. A VPN, an antivirus program or IPv6 that is on but doesn't work can
  cause this.
- **Spotify refused it.** The key is probably a wrong one: it must be the key from the Soloist page, which starts with
  `spak_`, not your app's Client ID or Client Secret.

If nothing happens at all, try your phone, because Spotify's computer app sometimes doesn't finish connecting.

Spotify makes each Soloist download stop working after 90 days. Hush says so when that happens. On
Windows, start the Hush installer again and tick **Soloist** to get the latest one.

## If something is slow

Settings → Help lists the latest requests with their answer and how long they took. `hush --timing` prints the same
while it runs, on Windows `hush.exe --timing 2> hush.log` in a Command Prompt. Neither says what you play, search for or
own, so the list is safe to share.

## Something else

Open an [issue](../../../issues) and say which system you use, what you did and what you saw. The list in Settings → Help
is safe to add. Never post your session file or your Soloist key.
