# Pear Music

Pear Music is a free music player for Windows, Linux and iPhone that looks like Apple Music, finds and downloads songs from YouTube Music and SoundCloud, and shows synced, karaoke-style lyrics.

What sets it apart: Cinema lyric videos, an EQ and effects, crossfade, listening stats, and it plays your own files too.

![Pear Music home screen with synced lyrics](docs/screenshot-home.jpg)

![Cinema: full-screen lyric video](docs/screenshot-cinema.jpg)

<sub>Screenshots use a made-up demo library.</sub>

## Download

### Windows 10/11

1. Download `pear-music-windows-x86_64.msi` from the [latest release](https://github.com/willssOne/itmp/releases/latest).
2. Double-click it. Pear Music installs for every user and shows up in the Start menu. Installing a newer MSI replaces the old version.
3. Start Pear Music. On first launch it downloads the helpers it needs (yt-dlp, ffmpeg, mpv) by itself.

### Linux

1. Run the installer: `curl -fsSL https://raw.githubusercontent.com/willssOne/itmp/main/scripts/install-linux.sh | sh`. It installs Pear Music to `/usr/local/bin` with a menu entry, installs `mpv` and `curl` from your package manager if they're missing (asks for your password), and removes older copies.
2. Start Pear Music. On first launch it downloads yt-dlp and ffmpeg if you don't have them. Needs glibc 2.35+ (Ubuntu 22.04 or newer).

### iPhone

[Install Pear Music with SideStore](ios/README.md#install-on-iphone-with-sidestore-free) on iOS 17 or later. Once SideStore is set up, add the [Pear Music source](https://raw.githubusercontent.com/willssOne/itmp/main/sidestore/source.json) to get updates.

To copy music or control playback, open **Settings → Devices → Pair a phone** on the desktop and [enter the code on your iPhone](ios/README.md#devices-and-listen-together).

Windows and Linux check for updates automatically.

## What you can do

- **Stream on desktop** — Play an online song or add it to the queue. Pear buffers the audio as you listen and reuses cached portions when you seek or replay. Online songs still need a connection to resolve the source. Right-click a song and choose **Download for Offline Listening** to save the complete recording. Native crossfade and surround encoding require local files.

- **Search & download**: find and download songs from YouTube Music and SoundCloud, open Spotify artist pages, and import Spotify playlists, CSV/JSON exports or local folders.
- **Synced lyrics**: big, bold lines that fill in as the song plays, and a click on any line jumps there. Lyrics a little early or late? Nudge them with `[` and `]`. Wrong match? Search for lyrics and pick the right one.
- **Cinema**: a live lyric video for whatever's playing: storm clouds, a night drive, liquid chrome, a photocopied zine, a manga page, stained glass, embroidery a fan edit cut from the song's own music video, and many more scenes made from the cover art, words that move with the singing, and lighting that follows the beat.
- **Sound**: a 10-band EQ, effects and one-click vibes, speed and pitch control, and crossfade. On Linux, a smart mix starts each song on the beat.
- **Library**: playlists with picture or GIF covers, smart playlists that fill themselves, star ratings, Loved Songs, and every artist and album.
- **Discover**: start a Song Radio from any song, or find a song by a line you remember from its lyrics.
- **Stats**: listening minutes, top artists, tracks and albums, and your listening streaks.
- **Terminal mode**: prefer the terminal? Run `pear-music --tui` for the same player, with the same library and settings.

## FAQ

- **Is it free?** Yes. It's open source under the MIT license.
- **Where are my songs stored?** The default Linux folder is `~/.local/share/itmp`. The `streams/` subfolder holds 256 KiB ranges or individual HLS segments. They share the playback cache limit (500 MB by default) with temporary songs. Downloads stay outside that limit.
- **Why do I need mpv and yt-dlp?** yt-dlp finds and downloads songs. mpv handles playback on Windows and macOS; on Linux it handles online streams, unlinked speed/pitch and some local formats.
- **Does AI 5.1 surround help on headphones?** Not on stereo. It only plays the 5.1 version on 5.1 outputs; on stereo the original plays.

## Details

`pear-music` opens a GPU-rendered desktop window built with [GPUI](https://gpui.rs) (Zed's UI framework). If you'd rather stay in the terminal, the same player also runs as a full terminal UI with `pear-music --tui`.

> Pear Music used to be called **itmp** (In-Terminal Music Player). It keeps the old data folders (`~/.local/share/itmp`, `~/.config/itmp`) and `ITMP_*` variables, so nothing moves when you upgrade.

<details>
<summary>Features</summary>

- **Apple Music-style layout**: Home (quick mixes, Recently Played, your top songs and artists, and "pick up where you left off" with your queue), Recently Added, Artists, Albums, Songs, Loved Songs and playlists in the sidebar, with back / forward history (Alt+←/→, mouse side buttons). Every artist and album name is a link. Cinema, EQ & Visualizer and Replay live in the toolbar's film and "…" buttons. Smooth scrolling everywhere, and only the rows on screen are drawn, so long libraries stay fluid.
- **Worldwide listens**: real play counts from Last.fm on songs and albums once Last.fm is connected; until then a Deezer popularity meter (labelled as popularity, never as plays).
- **Library care**: Find Duplicates, Hide from Shuffle, Save Queue as Playlist, drag to reorder Playing Next, a global lyric offset for Bluetooth delay, and Reduce Motion.
- **Now playing**: shuffle / previous / play / next / repeat, a now-playing "LCD" with artwork, a seek bar you can click or drag, volume, and a full-screen Now Playing view over a blurred backdrop of the album art.
- **Word-by-word synced lyrics**:
  - Big bold lines tinted with the album's color, filled in letter by letter and gliding to the current line. Click any line to jump there.
  - Optional word-accurate sync (`pear-music setup-sync`): a local Whisper model force-aligns the lyrics to the audio (about 15 s per song on CPU, cached as `.words.json`). Without it, an audio-envelope estimate (via `ffmpeg`) is used.
  - Parenthesized adlibs `( ... )` animate on their own timeline alongside the main vocals.
  - Per-track sync nudge (`[` / `]` / `\`), saved automatically.
  - Genius annotations: ask what a lyric means with `?`.
  - Lyrics search & pick: when the match is wrong, search for synced lyrics and pick the right one.
- **Cinema mode**: a lyric video for whatever's playing, drawn by shaders. A director picks scenes that suit the song and cuts between them with the music, or you hold one (`1`–`9` for the first nine, `N` / `P` to step through all of them, `0` for the director). Everything about it can be changed in its settings (`C`): each scene's own options (the metal in Mercury, the weather in Night Drive…), which scenes the director may use, lyric styles (`V`) with typeface, size and place, looks (`B`), the colours, and sliders for the camera and the picture. Blackout cuts up the song's music video: it is downloaded (small, without sound) the first time the scene is on, and its settings let you try another video or choose a file of your own. `X` puts up widescreen bars. It needs a graphics driver with Vulkan (any from the last few years); without one, and on macOS, you get a simpler version.
- **Playlists**: covers from your own pictures, GIFs or video clips, chosen when you create the playlist or later (or drop a file on the cover). Select several songs with `Ctrl`/`Shift`+click, drag to reorder, rename, duplicate, undo a delete, and import or export M3U.
- **Smart playlists**: rules on rating, plays, love, length and when a song was added or last played, with ready-made ones like Most Played.
- **Song Radio, Get Info & ratings**: right-click a song to queue similar ones, edit its title, artist and album, or rate it 1–5.
- **Find by lyrics**: search the saved lyrics of your whole library for a line.
- **Desktop controls** (Linux): media keys, `playerctl` and your desktop's player widget work through MPRIS, with optional song notifications.
- **Spotify, YouTube Music & SoundCloud**: search and download songs, open Spotify artist profiles and top tracks, like artists, and import Spotify playlists/albums, CSV/JSON exports or local folders. Optional OAuth PKCE login.
- **10-band EQ & visualizer**: 10 octave bands (`31 Hz` to `16 kHz`, `-12` to `+12 dB`) gliding live to new settings, 9 presets, and a 60 fps audio-reactive visualizer (Bars, Mirror, Wave, Pulse).
- **Crossfade** (Linux): up to 12 s, adjustable in Settings → Transitions. Smart mix reads each song's tempo, key, intro and outro, starts the next song on the beat and shortens the fade when songs clash. Beatmatch syncs the two tempos (pitch untouched) and swaps the bass like a DJ.
- **Effects & vibes**: reverb, 8D, stereo width, vocal cut, loudness normalizer and tones (Lo-Fi, Underwater with adjustable cutoff and warmth, Club Bass, AM Radio), plus one-click vibes. Changes blend in instead of jumping.
- **Light on the machine**: on Linux most local songs play in-process (no mpv running), and the GPU animates the interface, so idle and background CPU use stay low.
- **Speed & pitch**: `0.50x` to `2.00x`, up to an octave either way. Linked by default like a record player, or unlinked to change them separately. Lyrics stay in sync. Changing them separately needs mpv 0.40 or newer.
- **AI 5.1 surround** (optional): `pear-music setup-surround` installs a Demucs-based upmixer that turns songs into Dolby Digital 5.1 AC-3 mixes.
- **Queue, stats & scrobbling**: a Playing Next queue with history, listening stats (minutes, top artists, tracks, albums, streaks), and automatic Last.fm / ListenBrainz scrobbling.
- **Censor filter**: stars out explicit words on screen and briefly softens them in the audio using the synced lyric timings, with a **Vocal dip** or **Underwater** sound. Add your own words, one per line, in `~/.config/itmp/censor.txt`.
- **Offline cache**: songs, cover art, lyrics and metadata are cached on disk with a 500 MB LRU limit by default. Loved songs are never evicted.
- **Themes**: follows the active Omarchy theme live, or pick a built-in preset in Settings.
- **Cross-platform**: Linux, macOS and Windows.

</details>

<details>
<summary>Requirements</summary>

- Rust toolchain (`cargo`) to build, or grab a prebuilt Linux or Windows binary from [Releases](https://github.com/willssOne/itmp/releases)
- Runtime tools (Pear Music downloads yt-dlp and ffmpeg, plus mpv on Windows, into `itmp-tools` next to its library on first launch if they are missing; `pear-music setup-tools` does it from the terminal):
  - [`mpv`](https://mpv.io/) 0.40+ (playback on macOS and Windows; on Linux for streaming, unlinked speed / pitch and formats the built-in engine can't play)
  - [`yt-dlp`](https://github.com/yt-dlp/yt-dlp) (song search & download)
  - [`ffmpeg`](https://ffmpeg.org/) (lyric envelope extraction & visualizer)

</details>

<details>
<summary>Install</summary>

### Linux (prebuilt)

System-wide, removing older copies (uses sudo; with no argument it downloads the latest release):

```bash
sh scripts/install-linux.sh [pear-music-linux-x86_64]
```

Or just for you: `install -Dm755 pear-music-linux-x86_64 ~/.local/bin/pear-music`.

### Windows

Install `pear-music-windows-x86_64.msi` from the [latest release](https://github.com/willssOne/itmp/releases/latest) (Program Files, Start menu, PATH), or run the standalone `pear-music-windows-x86_64.exe`. Either way the runtime tools are downloaded on first launch. An MSI install updates itself by downloading the next MSI and running it when you close the app.

### From source (Linux / macOS / Windows)

```bash
git clone https://github.com/willssOne/itmp.git
cd itmp
cargo build --release
install -Dm755 target/release/pear-music ~/.local/bin/pear-music
```

Or install directly with Cargo:

```bash
cargo install --path .
```

</details>

<details>
<summary>Usage</summary>

```bash
pear-music    # open the desktop app
pear-music --tui    # or run it in the terminal instead
```

### App shortcuts

| Shortcut | Action |
| --- | --- |
| `Space` | Play / pause |
| `←` / `→` | Seek 5 s (`Shift` for longer) |
| `Ctrl+←` / `Ctrl+→` | Previous / next song |
| `Ctrl+↑` / `Ctrl+↓` | Volume |
| `Ctrl+K` / `Ctrl+P` | Command palette |
| `Ctrl+F` | Search |
| `Ctrl+L` / `Ctrl+U` | Lyrics / Playing Next panel |
| `Ctrl+Shift+F` | Full-screen Now Playing |
| `Ctrl+Shift+C` | Cinema |
| `Ctrl+E` | EQ & visualizer |
| `Ctrl+I` | Listening stats |
| `Ctrl+,` | Settings |
| `Ctrl+J` | Downloads |
| `Ctrl+N` / `Ctrl+O` | New playlist / import music |
| `l` / `m` / `z` / `r` | Love song / mute / shuffle / cycle repeat |
| `q` / `w` | Queue selected / play selected next |
| `a` / `j` | Go to artist / jump to playing song |
| `[` / `]` / `\` | Nudge lyric sync earlier / later / reset |
| `?` | Explain the current lyric (Genius) |
| `F1` | Help |
| `Esc` | Close full screen, a popover or the search field |

Use `Cmd` instead of `Ctrl` on macOS. `F1` lists every shortcut.

### Command line

```bash
pear-music add <query or URL>              # Download song + cover art + synced .lrc
pear-music import <spotify|yt|path|csv>    # Import Spotify URL, YouTube, CSV/JSON, or local folder
pear-music spotify login <client-id>       # OAuth 2.0 PKCE login (Redirect URI: http://127.0.0.1:8888/callback)
pear-music spotify status|logout           # Check or remove Spotify login
pear-music lastfm login <key> <secret>     # Connect Last.fm for automatic scrobbling
pear-music lastfm status|logout            # Check or disconnect Last.fm
pear-music listenbrainz login <token>      # Connect ListenBrainz
pear-music listenbrainz status|logout      # Check or disconnect ListenBrainz
pear-music list                            # List cached tracks, lyrics, covers & playlists
pear-music stats [today|7d|30d|all]        # Listening minutes, top artists, tracks & history
pear-music prune                           # Prune cache to <= ITMP_CACHE_MB
```

Maintenance and optional extras:

```bash
pear-music setup-tools      # download any missing yt-dlp / ffmpeg (and mpv on Windows) now
pear-music setup-sync       # install word-level lyric sync (venv in ~/.local/share/itmp-align)
pear-music sync             # sync every downloaded song now
pear-music setup-surround   # install the AI 5.1 surround upmixer
pear-music surround [file]  # encode a file, or every cached song, to 5.1 AC-3
pear-music repair           # restore lost or mangled song names (also runs at startup)
```

### Configuration

- Cache directory: `$ITMP_CACHE_DIR` or `$XDG_DATA_HOME/itmp` (default `~/.local/share/itmp`)
- Cache size limit: `ITMP_CACHE_MB` (default `500`)
- Spotify session & saved links: `$XDG_CONFIG_HOME/itmp/spotify.json` (default `~/.config/itmp/spotify.json`, `0600`)
- Auto-update: set `PEAR_NO_UPDATE=1` to turn off the automatic check for new releases.

</details>

<details>
<summary>Terminal UI (optional)</summary>

`pear-music --tui` runs the same player in your terminal, sharing the same library, cache and settings as the app.

- Album art as real pixels in terminals with sixel or kitty graphics (foot, kitty, ghostty, wezterm), and 2x3 sextant block characters elsewhere (Alacritty, tmux). `ITMP_GRAPHICS=blocks` forces the latter.
- Mouse support: clickable controls, artist names and a click-to-seek progress bar.
- Windows Terminal or WezTerm recommended on Windows.

<details>
<summary>Terminal keybindings</summary>

| Key | Action |
|---|---|
| `Space` | Play / Pause |
| `Enter` / Click | Play selected track (or stream from Search / Spotify) |
| `n` / `b` | Next / Previous track |
| `Left` / `Right` | Seek `-5s` / `+5s` (or click the progress bar) |
| `+` / `-` | Volume up / down |
| `<` / `>` | Speed down / up (`0.05x` steps) |
| `{` / `}` | Pitch down / up (semitone steps) |
| `t` | Link / unlink speed and pitch |
| `0` | Reset speed and pitch |
| `z` | Toggle Shuffle |
| `r` | Cycle Repeat (`off` / `all` / `one`) |
| `l` | Like / Pin track (protects from LRU eviction) |
| `/` or `s` | Focus top Search bar |
| `A` or Click Artist | Open Spotify Artist Profile (avatar + top tracks) |
| `f` | Like / Follow artist (on Artist Profile, pins to Library sidebar) |
| `,` | Open Settings |
| `i` | Import Spotify URL, YouTube URL, CSV/JSON export, or local files/folder |
| `L` | Toggle live synced lyrics pane |
| `I` | Open Listening Stats & History |
| `V` / `E` | Open / toggle Visualizer & 10-band Equalizer view |
| `v` | Cycle visualizer style (`Bars` / `Mirror` / `Wave` / `Pulse`) |
| `R` | Force-refresh cached Artist, Album, Search, or Spotify page |
| `[` / `]` / `\` | Nudge lyric sync `-50ms` / `+50ms` / reset (saved per track) |
| `Q` | Add track to Up Next queue |
| `N` / `P` | Create playlist / Add track to playlist |
| `d` | Delete track from cache (or download in background in Search / Spotify) |
| `c` | Manually prune LRU cache |
| `Tab` | Switch focus between Library sidebar and main pane |
| `q` | Quit |

</details>

</details>

## License

MIT
