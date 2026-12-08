# itmp — In-Terminal Music Player

A fast Spotify-style music player written in Rust. `itmp` now opens a GPU-rendered desktop window built with [GPUI](https://gpui.rs) (Zed's UI framework); the original terminal UI is still available with `itmp --tui`.

## Desktop app (GPUI)

Run `itmp` to open the window. It's an Apple Music–style layout over the same engine (library, mpv playback, downloads, synced lyrics, stats and scrobbling):

- **Smooth scrolling everywhere**: the song list, queue and lyrics glide to their target instead of jumping a wheel notch at a time, and only the rows on screen are drawn, so long libraries stay fluid.
- **Top bar**: shuffle / previous / play / next / repeat, a now-playing "LCD" with artwork, title, a seek bar you can click or drag and time remaining, plus volume, Lyrics and Playing Next toggles.
- **Songs, Loved Songs and playlists** in the sidebar, with search at the top (song names, artists, Spotify links or local paths). Double-click a row to play it; hover a row to queue it next (`+`) or love it.
- **Lyrics panel**: big bold lines tinted with the album's color, filled in word by word, gliding to the current line. Click any line to jump there.
- **Full-screen Now Playing**: click the artwork for a large cover, controls and lyrics over a blurred backdrop of the album art.
- **Animations**: views and panels fade and slide in, the playing song shows bouncing bars, and status messages float up as toasts.

| Shortcut | Action |
| --- | --- |
| `Space` | Play / pause |
| `←` / `→` | Seek 5 s |
| `Ctrl+←` / `Ctrl+→` | Previous / next song |
| `Ctrl+↑` / `Ctrl+↓` | Volume |
| `Ctrl+F` | Search |
| `Ctrl+L` / `Ctrl+U` | Lyrics / Playing Next panel |
| `Ctrl+Shift+F` | Full-screen Now Playing |
| `Esc` | Close full screen / leave the search field |

(Use `Cmd` instead of `Ctrl` on macOS.) Artist and album pages, Stats, Settings, the EQ/visualizer and Cinema haven't been ported to the window yet. They're all still in `itmp --tui`.

## Features (terminal UI)

- **Spotify-Style Top Bar**: `[ itmp ]` home button, always-visible Search bar + `[ Search ]` button, and `[ Settings ]` button right at the top.
- **Visual In-App Search**: Search songs and artists with `4x2` truecolor thumbnails next to every result, `[CACHED]` indicators, and clickable artist names.
- **Spotify Artist Profiles & Liked Artists**: Click any artist name (in Library, Search, Now Playing, or press `A`) to load their profile, avatar, and Top Tracks from Spotify; like/follow artists (`f`) to pin them under `Artists` in your Library sidebar.
- **Settings Menu (`,`)**: Manage your LRU audio cache (gauge, `-100 MB` / `+100 MB` limit adjuster, manual prune) and link Spotify playlists/albums, CSV/JSON exports, or OAuth PKCE login in one place.
- **Live Word-by-Word Synced Lyrics**:
  - Optional word-accurate sync (`itmp setup-sync`): a local Whisper model force-aligns the lyrics to the audio (about 15 s per song on CPU, cached as `.words.json`). Press `S` to re-fetch and re-sync.
  - Without it, an audio-envelope estimate (via `ffmpeg`) is used.
  - The characters just ahead of the one being sung glow softly, so you can read into the line.
  - **Parallel same-line adlibs**: Parenthesized adlibs `( ... )` animate on their own timeline simultaneously alongside main vocals on the same line.
  - Live per-track sync nudge (`[` / `]` / `\`) saved automatically.
- **Speed & Pitch**: Slow songs down or speed them up from the player bar or keyboard (`0.50x`-`2.00x`, up to an octave either way). Linked by default, so changing one automatically sets the other, like a record player (`pitch = 12 * log2(speed)` semitones); unlink to change them independently. The setting is saved, and lyrics and the censor filter stay in sync. Needs mpv 0.40 or newer.
- **Album Art in Terminal**: Real pixels in terminals with sixel or kitty graphics (foot, kitty, ghostty, wezterm); 2x3 sextant block characters elsewhere (Alacritty, tmux). `ITMP_GRAPHICS=blocks` forces the latter.
- **Censor Filter**: Toggle in Settings (`x`). Stars out explicit words on screen and briefly softens them in the audio using the synced lyric timings: a quick crossfade into a **Vocal dip** (the voice ducks, the beat stays) or **Underwater** sound, switchable in Settings (`v`). It deliberately covers little, so the end of a long word can slip through; songs without lyrics play unfiltered and are marked. Add your own words, one per line, in `~/.config/itmp/censor.txt`.
- **Mouse & Keyboard Controls**: Clickable Play/Pause, Prev, Next, Shuffle, Repeat, Like, Artist, Lyrics toggle, Volume `[-]`/`[+]`, and click-to-seek progress bar with elapsed, total, and `-MM:SS left` countdown.
- **10-Band Graphic Equalizer & Live Visualizer (`V` / `E`)**:
  - 10 octave bands (`31 Hz`–`16 kHz`, `-12 dB` to `+12 dB`) applied live in `mpv` with automatic headroom attenuation and 9 built-in presets (`Flat`, `Bass Boost`, `808 / Sub`, `Hip-Hop`, `Vocal`, `Electronic`, `Rock`, `Late Night`, `Treble`). Click, drag, or scroll any slider.
  - Real audio-reactive 60 fps visualizer (background `ffmpeg` PCM decode + pure-Rust 512-pt FFT) with 4 styles (`v` to cycle): **Bars**, **Mirror**, **Wave**, and **Pulse**. Shown live above synced lyrics while playing and full-size in the EQ & Viz view.
- **Instant Metadata & Thumbnail Cache**: Visited artist profiles, albums, Spotify collections, Genius annotations, recent searches, and cover art are cached persistently on disk (`R` to force-refresh).
- **Cross-Platform (Linux, macOS & Windows)**: Native Windows named-pipe IPC for `mpv`, Windows Job Object cleanup, `BCryptGenRandom` PKCE, and prebuilt Windows `.exe` releases.
- **Themed UI**: Follows the active Omarchy theme live, with a built-in fallback palette. No emojis or heavy GUI frameworks.

## Requirements

- Rust toolchain (`cargo`) to build (or grab a prebuilt binary from [Releases](https://github.com/willssOne/itmp/releases))
- Runtime CLI tools:
  - [`mpv`](https://mpv.io/) 0.40+ (audio playback via Unix IPC socket / Windows named pipe)
  - [`yt-dlp`](https://github.com/yt-dlp/yt-dlp) (song search & download)
  - [`ffmpeg`](https://ffmpeg.org/) (vocal-band envelope extraction & FFT visualizer)
  - `curl` (LRCLIB lyrics, cover art, Spotify API — built into Windows 10/11)

## Install

### Windows (prebuilt `.exe`)

1. Download `itmp-windows-x86_64.exe` from the [latest GitHub Release](https://github.com/willssOne/itmp/releases/latest) (rename to `itmp.exe` and place anywhere on your `PATH`).
2. Install runtime dependencies (e.g. with Chocolatey or WinGet):
   ```powershell
   choco install mpv yt-dlp ffmpeg -y
   # or: winget install shinchiro.mpv yt-dlp.yt-dlp Gyan.FFmpeg
   ```
3. Restart your terminal (Windows Terminal or WezTerm recommended) and run `itmp`.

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

### Maintenance

```bash
itmp setup-sync   # install word-level lyric sync (venv in ~/.local/share/itmp-align)
itmp sync         # sync every downloaded song now
itmp repair       # restore lost or mangled song names (also runs at startup)
```

### Launch TUI

```bash
itmp
```

### Keybindings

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
| `l` | Like / Pin track (protects from 500 MB LRU eviction) |
| `/` or `s` | Focus top Search bar |
| `A` or Click Artist | Open Spotify Artist Profile (avatar + top tracks) |
| `f` | Like / Follow artist (on Artist Profile -> pins to Library sidebar) |
| `,` | Open Settings (Cache gauge/limit + Spotify playlist linking & OAuth) |
| `i` | Import Spotify URL, YouTube URL, CSV/JSON export, or local files/folder |
| `L` | Toggle live synced lyrics pane |
| `I` | Open Listening Stats & History (minutes, top artists, tracks, albums, streaks) |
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

### CLI Commands

```bash
itmp                                 # Launch TUI
itmp add <query or URL>              # Download song + cover art + synced .lrc
itmp import <spotify|yt|path|csv>    # Import Spotify URL, YouTube, CSV/JSON, or local folder
itmp spotify login <client-id>       # OAuth 2.0 PKCE login (Redirect URI: http://127.0.0.1:8888/callback)
itmp spotify status                  # Check Spotify login status
itmp spotify logout                  # Remove saved Spotify tokens
itmp lastfm login <key> <secret>     # Connect Last.fm for automatic scrobbling
itmp lastfm status|logout            # Check or disconnect Last.fm
itmp listenbrainz login <token>      # Connect ListenBrainz (1-paste token)
itmp listenbrainz status|logout      # Check or disconnect ListenBrainz
itmp list                            # List cached tracks, lyrics, covers & playlists
itmp stats [today|7d|30d|all]        # Show listening minutes, top artists, tracks & history
itmp prune                           # Prune cache to <= ITMP_CACHE_MB
```

### Configuration

- Cache directory: `$ITMP_CACHE_DIR` or `$XDG_DATA_HOME/itmp` (default `~/.local/share/itmp`)
- Cache size limit: `ITMP_CACHE_MB` (default `500`)
- Spotify session & saved links: `$XDG_CONFIG_HOME/itmp/spotify.json` (default `~/.config/itmp/spotify.json`, `0600`)

## License

MIT
