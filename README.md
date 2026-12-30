# Overtone

A music bar for Windows that floats *over* your screen and takes its *tone* from the album cover.
When Spotify plays, a line of light spreads across the top of the screen and opens into a waveform with
the cover, the title and two lines of synced lyrics. When the music stops, it folds away.

- Clicks pass through it. Move the mouse over it and it fades almost completely.
- It takes 5% of the screen height, starts 10% from the left, and leaves the window buttons free.
- One line hangs from the top edge and shows the spectrum: bass on the left, treble on the right. It listens to Spotify only.
- Spotify's volume makes no difference to the wave, unless it is muted.
- Kicks pulse the cover. Snares and claps light the lyrics from behind.
- A new song rides in on a wave that washes the old one away.
- Click its tray icon for **Options** and **Quit Overtone**.

## Run

    target\release\overtone.exe

## Options

Changes apply at once and are saved in `%APPDATA%\Overtone\options.txt`.

- **Kick range**, **Snare and clap range**: drag both ends to choose the frequencies to listen to. The bars show the
  live sound, and the lamp next to the name flashes on every hit.
- **Sensitivity**: higher finds softer hits, but also more false ones.
- **Reactivity**, **Smoothing**, **Quiet sounds down to**: height, speed and depth of the wave.
- **Lyrics timing**: moves the lyrics earlier or later when they are off.
- **Hide on fullscreen**: the bar folds away while a fullscreen app covers the main screen, and comes back after it.
- **Start with Windows** points to the program where it is now. Switch it off and on again after moving the file.

## Build

    cargo build --release

Needs Rust with the `x86_64-pc-windows-gnullvm` toolchain, and Windows 11 or Windows 10 build 20348 or later
(for per-app audio capture). `cargo test` runs the checks.

## How it works

| File | Job |
| --- | --- |
| `src/media.rs` | Track, cover and position, from the media session Spotify publishes in Windows. Cover colours. |
| `src/lyrics.rs` | Synced lyrics from [lrclib.net](https://lrclib.net). |
| `src/audio.rs` | Records Spotify's own sound and turns it into 64 frequency bands. Finds kicks and snares by their attack. |
| `src/render.rs`, `src/overlay.hlsl` | Draws the bar on the GPU. The look lives in the `.hlsl` file. |
| `src/options.rs`, `src/panel.rs` | The options, their file, start with Windows, and the options window. |
| `src/main.rs` | Window, tray icon, layout and animation. |

No Spotify login or API key is needed. To find lyrics, the app sends the artist, title, album and length of
each song to lrclib.net. Nothing else leaves the computer, and audio is never stored.
