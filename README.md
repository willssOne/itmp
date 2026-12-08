# itmp

A fast music player written in Rust, with word-by-word synced lyrics, album art, Spotify import, an EQ and visualizer, and a 3D lyric "Cinema" mode.

`itmp` opens a GPU-rendered desktop window built with [GPUI](https://gpui.rs) (Zed's UI framework). If you'd rather stay in the terminal, the same player also runs as a full terminal UI with `itmp --tui`.

> The name comes from its first version, an **I**n-**T**erminal **M**usic **P**layer. It's a desktop app first now, and the terminal UI is still there if you want it.

## Features

- **Apple Music-style layout**: Songs, Loved Songs, playlists, artists and albums in the sidebar, with search at the top (song names, artists, Spotify links or local paths). Smooth scrolling everywhere, and only the rows on screen are drawn, so long libraries stay fluid.
- **Now playing**: shuffle / previous / play / next / repeat, a now-playing "LCD" with artwork, a seek bar you can click or drag, volume, and a full-screen Now Playing view over a blurred backdrop of the album art.
- **Word-by-word synced lyrics**:
  - Big bold lines tinted with the album's color, filled in letter by letter and gliding to the current line. Click any line to jump there.
  - Optional word-accurate sync (`itmp setup-sync`): a local Whisper model force-aligns the lyrics to the audio (about 15 s per song on CPU, cached as `.words.json`). Without it, an audio-envelope estimate (via `ffmpeg`) is used.
  - Parenthesized adlibs `( ... )` animate on their own timeline alongside the main vocals.
  - Per-track sync nudge (`[` / `]` / `\`), saved automatically.
  - Genius annotations: ask what a lyric means with `?`.
- **Cinema mode**: a 3D, audio-reactive lyric video for whatever's playing, with an auto-director camera, 3D props, moods, particles and bass-driven camera shake. `itmp hyper-analyze` pre-analyzes songs for lyric-driven scenes.
- **Spotify, YouTube Music & SoundCloud**: search and download songs, open Spotify artist profiles and top tracks, like artists, and import Spotify playlists/albums, CSV/JSON exports or local folders. Optional OAuth PKCE login.
- **10-band EQ & visualizer**: 10 octave bands (`31 Hz` to `16 kHz`, `-12` to `+12 dB`) applied live in `mpv`, 9 presets, and a 60 fps audio-reactive visualizer (Bars, Mirror, Wave, Pulse).
- **Speed & pitch**: `0.50x` to `2.00x`, up to an octave either way. Linked by default like a record player, or unlinked to change them separately. Lyrics stay in sync. Needs mpv 0.40 or newer.
- **AI 5.1 surround** (optional): `itmp setup-surround` installs a Demucs-based upmixer that turns songs into Dolby Digital 5.1 AC-3 mixes.
- **Queue, stats & scrobbling**: a Playing Next queue with history, listening stats (minutes, top artists, tracks, albums, streaks), and automatic Last.fm / ListenBrainz scrobbling.
- **Censor filter**: stars out explicit words on screen and briefly softens them in the audio using the synced lyric timings, with a **Vocal dip** or **Underwater** sound. Add your own words, one per line, in `~/.config/itmp/censor.txt`.
- **Offline cache**: songs, cover art, lyrics and metadata are cached on disk with a 500 MB LRU limit by default. Loved songs are never evicted.
- **Themes**: follows the active Omarchy theme live, or pick a built-in preset in Settings.
- **Cross-platform**: Linux, macOS and Windows, with prebuilt Windows `.exe` releases.

## Requirements

- Rust toolchain (`cargo`) to build, or grab a prebuilt binary from [Releases](https://github.com/willssOne/itmp/releases)
- Runtime tools:
  - [`mpv`](https://mpv.io/) 0.40+ (playback)
  - [`yt-dlp`](https://github.com/yt-dlp/yt-dlp) (song search & download)
  - [`ffmpeg`](https://ffmpeg.org/) (lyric envelope extraction & visualizer)
  - `curl` (lyrics, cover art, Spotify API; built into Windows 10/11)

## Install

### Windows (prebuilt `.exe`)

1. Download `itmp-windows-x86_64.exe` from the [latest release](https://github.com/willssOne/itmp/releases/latest), rename it to `itmp.exe` and put it anywhere on your `PATH`.
2. Install the runtime tools (with Chocolatey or WinGet):
   ```powershell
   choco install mpv yt-dlp ffmpeg -y
   # or: winget install shinchiro.mpv yt-dlp.yt-dlp Gyan.FFmpeg
   ```
3. Run `itmp`.

### From source (Linux / macOS / Windows)

```bash
git clone https://github.com/willssOne/itmp.git
cd itmp
cargo build --release
install -Dm755 target/release/itmp ~/.local/bin/itmp
```

Or install directly with Cargo:

```bash
cargo install --path .
```

## Usage

```bash
itmp          # open the desktop app
itmp --tui    # or run it in the terminal instead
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
itmp add <query or URL>              # Download song + cover art + synced .lrc
itmp import <spotify|yt|path|csv>    # Import Spotify URL, YouTube, CSV/JSON, or local folder
itmp spotify login <client-id>       # OAuth 2.0 PKCE login (Redirect URI: http://127.0.0.1:8888/callback)
itmp spotify status|logout           # Check or remove Spotify login
itmp lastfm login <key> <secret>     # Connect Last.fm for automatic scrobbling
itmp lastfm status|logout            # Check or disconnect Last.fm
itmp listenbrainz login <token>      # Connect ListenBrainz
itmp listenbrainz status|logout      # Check or disconnect ListenBrainz
itmp list                            # List cached tracks, lyrics, covers & playlists
itmp stats [today|7d|30d|all]        # Listening minutes, top artists, tracks & history
itmp prune                           # Prune cache to <= ITMP_CACHE_MB
itmp hyper-analyze <song | all>      # Pre-analyze songs for Cinema
```

Maintenance and optional extras:

```bash
itmp setup-sync       # install word-level lyric sync (venv in ~/.local/share/itmp-align)
itmp sync             # sync every downloaded song now
itmp setup-surround   # install the AI 5.1 surround upmixer
itmp surround [file]  # encode a file, or every cached song, to 5.1 AC-3
itmp repair           # restore lost or mangled song names (also runs at startup)
```

### Configuration

- Cache directory: `$ITMP_CACHE_DIR` or `$XDG_DATA_HOME/itmp` (default `~/.local/share/itmp`)
- Cache size limit: `ITMP_CACHE_MB` (default `500`)
- Spotify session & saved links: `$XDG_CONFIG_HOME/itmp/spotify.json` (default `~/.config/itmp/spotify.json`, `0600`)

## Terminal UI (optional)

`itmp --tui` runs the same player in your terminal, sharing the same library, cache and settings as the app.

- Album art as real pixels in terminals with sixel or kitty graphics (foot, kitty, ghostty, wezterm), and 2x3 sextant block characters elsewhere (Alacritty, tmux). `ITMP_GRAPHICS=blocks` forces the latter.
- Mouse support: clickable controls, artist names and a click-to-seek progress bar.
- Windows Terminal or WezTerm recommended on Windows.

<details>
<summary>Terminal keybindings</summary>

| Key | Action |
|---|---|
| `Space` | Play / Pause |
| `Enter` / Click | Play selected track (or download & play in Search / Spotify) |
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

## License

MIT
