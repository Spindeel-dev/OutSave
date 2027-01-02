# OutSave

Instant replay recorder for games on Windows 10 (1803+) and 11, written in Rust.
It keeps the last moments of your game in a buffer and saves them to MP4 when you press a shortcut.

OutSave was called **ReClip** before version 0.11. ReClip updates itself to OutSave and keeps your settings, clips and folders.
Some hidden names, such as the Stream Deck plugin's ID, still say `reclip` so that older versions and buttons keep working.

## Getting started

1. Download `OutSave-Setup.exe` from **Releases** and run it, or unpack `OutSave-portable.zip` and run `outsave.exe`.
   An older version running in the background is closed and its settings are kept.
2. Open **Settings > General > Run test**. After 8 seconds you see the graphics card, the encoder and a test clip.
3. Press **F8** in a game. The clip shows up in **Library**. **F9** starts and **F10** stops a screen recording of any length.

Closing the window does not stop recording (change it in **Settings > General**). Quit there or from the tray icon
(color = recording, gray = waiting).

Languages: English, Svenska, Deutsch, Espanol, Polski. Change it in **Settings > General**.

The whole monitor with the game is recorded, so alt-tabbing shows your desktop in the clip.
Deleted clips wait in the Trash for 30 days, then they are removed for good.
To delete, copy or join many clips at once, press **Select** in the library (or Ctrl+click, Shift+click, Ctrl+A).
With HDR turned on in Windows, clips are converted to normal colors that look right everywhere.
Clips stay on your drive. OutSave goes online only to look for updates and to send a clip when you ask it to ([privacy policy](PRIVACY.md)).

OutSave updates itself when you aren't playing. Turn it off or check by hand in **Settings > General > Updates**.
The portable version only tells you about a new version.

To uninstall, open **Windows Settings > Apps > OutSave**. Your clips stay.

A game can have its own clip length, resolution, frame rate and bitrate: **Settings > Games**, the sliders next to its name.

**Settings > Recording > Codec**: HEVC and AV1 look sharper than H.264 at the same file size, if your graphics card can record them (AV1: GeForce RTX 40, Radeon RX 7000,
Intel Arc or newer). To show them, Windows may need a free or paid video extension from the Microsoft Store. Clips sent to Discord and edited clips are H.264.

**Library > Montage** joins several clips into one movie: pick the best part of each, a transition and your own music.

## Discord, games and Stream Deck

All of them are in **Settings > Integrations**.

- **Discord profile** shows OutSave, the game, the time and a download button on your profile while recording. Off until you turn it on.
  Discord shows one "Playing" status at a time, so OutSave takes the place of the game's own status.
  The name and icon come from the OutSave app at https://discord.com/developers/applications (its ID is `APP_ID` in `src/discord.rs`,
  the icon is loaded from `assets/discord-logo.png` in this repository). If you publish a changed version of OutSave, create your own app and use its ID.
- **Discord channels** sends a clip to your server from the **Share** window. Add the channel's webhook address once.
  Clips too big for the server are made smaller first.
- **FiveM** lets the server you play on save clips, for example after a kill or a robbery. Off until you turn it on.
  Server owners: the resource is `OutSave-FiveM.zip` next to `outsave.exe`, or [packaging/fivem/outsave](packaging/fivem/outsave/README.md).
- **Counter-Strike 2** saves your best rounds by itself, using Valve's Game State Integration. Nothing is changed in the game apart from one small settings file.
- **Stream Deck** installs `OutSave.streamDeckPlugin` with eight buttons: save clip, record screen, pause recording, pause buffer,
  mute microphone, mute game sound, screenshot and open OutSave.

## Editor shortcuts

Space = play, arrows = 1 s, Shift + arrows = 1 frame, S = split, I / O = start / end of the part, Del = delete the part,
Ctrl+Z / Ctrl+Y = undo / redo, mouse wheel = zoom the timeline. In the player: F = full screen.

Audio tracks in a clip: Mix, Game and, if separate, Microphone and Discord. Per-app sound needs Windows 10 2004+.

## Why it is light

- Frames never leave the graphics card: DXGI Desktop Duplication -> GPU video processor (scale, cursor, NV12)
  -> NVENC / AMF / Quick Sync. Only the compressed stream reaches RAM.
- One minute of 1080p60 is about 120 MB. Up to 2 minutes stay in RAM, longer buffers go to
  `%LOCALAPPDATA%\OutSave\buffer` and delete themselves.
- Saving and simple trimming copy packets without re-encoding. Cuts in the middle, a new format or speed are encoded again.
- The window is a separate process. Close it and its memory is freed.
- Nothing is injected into the game.

## Build

Install Rust from https://rustup.rs (with the MSVC build tools), then run `cargo build --release`.
The result is `target\release\outsave.exe`. Tests: `cargo test`.

Installer: `packaging\setup\build.ps1` (downloads Inno Setup). Microsoft Store package: `packaging\msix\build.ps1`
(put the name from Partner Center in `identity.json`).

## Code

| File | Purpose |
|---|---|
| `src/ring.rs`, `src/spool.rs` | replay buffer, disk part |
| `src/mp4.rs`, `src/codec.rs`, `src/edit.rs` | writing, reading and trimming MP4 |
| `src/record.rs` | screen recordings written straight to a file |
| `src/store.rs` | trash, storage limit |
| `src/export.rs`, `src/stretch.rs`, `src/win/transcode.rs` | export: cuts, format, speed, volume |
| `src/timeline.rs` | audio sync |
| `src/chime.rs` | sound of a saved clip |
| `src/i18n.rs`, `src/i18n_table.rs` | languages and texts |
| `src/config.rs`, `src/games.rs` | settings, game detection |
| `src/ui/` | app window |
| `src/hdr.rs`, `src/win/hdr.rs` | HDR picture to normal colors |
| `src/win/capture.rs`, `encoder.rs`, `audio.rs`, `engine.rs` | recording |
| `src/win/player.rs`, `sound.rs` | player |
| `src/win/app.rs`, `overlay.rs`, `shell.rs` and `src/toast.rs` | tray, shortcut, Windows integration |
| `src/discord.rs`, `src/win/discord.rs` | status on the Discord profile |
| `src/send.rs`, `src/win/http.rs` | clips to Discord channels, internet connection |
| `src/cs2.rs` | automatic clips from Counter-Strike 2 |
| `src/montage.rs`, `src/win/movie.rs`, `src/ui/movie.rs` | montage |
| `src/fivem.rs`, `packaging/fivem/` | link with FiveM servers and the server resource |
| `src/deck.rs`, `src/bin/streamdeck.rs`, `packaging/streamdeck/` | Stream Deck plugin |
| `src/update.rs`, `src/win/update.rs` | automatic updates |
| `src/win/store_app.rs` | Microsoft Store version |
| `packaging/` | installer, Store package, license list |
| `assets/` | logo, icons and the Onest font (OFL license) |

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).
Releases before their approval are unsigned. Team, privacy and system changes: [code signing policy](CODE_SIGNING.md).

## License

[GPL-3.0-or-later](LICENSE). Components from others are listed in [THIRD-PARTY.txt](THIRD-PARTY.txt).
