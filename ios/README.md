# Pear Music for iPhone

Requires iOS 17 or later. This standalone SwiftUI player imports local audio.
It does not sync the desktop database or play protected subscription downloads.

## Install on iPhone with SideStore (free)

You need no App Store listing, Mac or paid developer account. [SideStore](https://sidestore.io)
installs Pear Music with a free Apple ID and keeps it updated.

1. **One-time setup (needs a PC once).** Install SideStore on the iPhone by
   following the guide at https://sidestore.io. It asks for a pairing file made
   on a PC. After that setup, the PC is no longer needed.
2. **Add the Pear Music source.** Open this link on the iPhone:
   **[Add Pear Music to SideStore](sidestore://source?url=https://raw.githubusercontent.com/willssOne/itmp/main/sidestore/source.json)**
   Or paste this address in SideStore under Sources → +:
   `https://raw.githubusercontent.com/willssOne/itmp/main/sidestore/source.json`
3. **Install.** In SideStore, open Browse, tap **Pear Music**, then **Install**.
4. **Keep it up to date.** SideStore refreshes installed apps about every 7 days
   while the phone is on Wi-Fi. Keep its background refresh on: Settings → General →
   Background App Refresh → SideStore. New versions appear in SideStore under
   Sources, where you tap **Update**. If an app stops opening, open SideStore
   and tap **Refresh All**.

Free Apple IDs can keep only three sideloaded apps signed at once, and each
signature lasts seven days. The refresh is what keeps Pear Music working.

## Publish a release (maintainers)

Bump `MARKETING_VERSION` and `CURRENT_PROJECT_VERSION` in `ios/project.yml`, then
push a tag such as `ios-v2.4`. You can also run **Pear Music iPhone** from the
Actions tab with *release* set to true. The workflow builds `PearMusic.ipa`,
attaches it to a GitHub release that is not marked latest, and commits the
updated `sidestore/source.json` to `main`. The desktop updater reads only the
latest release, so these releases do not affect it.

## Get the unsigned IPA

A push containing the iOS files or workflow triggers **Pear Music iPhone**
in GitHub Actions. Once the workflow is on the default branch you can also
use **Run workflow** and select a branch. Open a successful run, download
**PearMusic-unsigned** under Artifacts and extract the ZIP once. Keep
**PearMusic.ipa** intact. Download on the phone or transfer to Files via
a private share. No Apple account, certificates or provisioning profiles
are needed in GitHub. The unsigned IPA needs local signing before it can run.

On a Mac with Xcode selected and XcodeGen installed, run
`bash ios/build.sh` from the repository root for the same device build.
The output is `ios/PearMusic.ipa`.

## Install or update from Linux

Connect an unlocked iPhone by USB, trust the computer and select the phone
in [iloader](https://github.com/nab138/iloader/releases). Sign in locally
and use **Import IPA** with PearMusic.ipa. When updating, use the same
account and identifier and keep the existing app installed to preserve
its music. Back up important files first. Trust the developer profile in
Settings → General → VPN & Device Management and enable Developer Mode
under Privacy & Security if prompted. With free provisioning, repeat the
install before the seven-day signature expires.

## USB import

For wireless copies, use [PC Library](#devices-and-listen-together). The optional Linux USB helper still works over a cable.

Install the iPhone app update (1.1 or later) and open it once. On Arch,
install libimobiledevice, usbmuxd, libplist, gcc, pkgconf, python, python-gobject, gtk4, ffmpeg
and zenity. Run `bash ios/linux/install.sh` once from this checkout.

1. Connect one unlocked, trusted iPhone by USB.
2. In desktop **Settings → Devices → USB transfer**, click **Choose songs**. You can also run `~/.local/bin/pear-music-usb`. Search your desktop tracks, tick
   songs and press **Send to iPhone**. Other files opens a file picker.
3. Return to Library on the phone. Version 1.2 checks for new songs every
   three seconds while active. On 1.1 tap the computer icon and Refresh library.

The helper copies to Documents/Music and skips existing names. WebM, Opus,
Ogg, WMA, MKA, MP4 and MKV audio is converted to AAC in a temporary M4A
file. Originals stay on the PC. This is a one-way copy, with no deletion
or automatic synchronization. The + button also imports audio from Files.

## Cinema on iPhone

Tap Cinema in the full player. Tap the picture to show the controls, then use
the arrows beside the scene name to step through 17 scenes. Tap the name to
select one or return to Auto. Auto uses the song and lyric pacing to change
scenes between phrases. Footage keeps the original moving cover.

The film menu sets lyric style, color treatment and widescreen bars. Choices
carry over between tracks. The iPhone scenes use mobile Metal effects inspired
by the desktop scenes. They follow the playback clock, respond to bass, and
respect Reduce Motion. Songs without timed lyrics show the title and artist
over the scene while the player looks for lyrics.

## Pear Music 2.2

Cinema is a port of the desktop "Edit" look: the cover is the footage (blurred
plate, slow Ken Burns zoom, film grain, vignette), lyrics pop in word by word
in Poppins ExtraBold with one DM Serif Display italic accent word, backing
vocals sit in their own band, and the bass drives short zoom punches. Tap to
show or hide the controls. Rotate the phone for the landscape Now Playing
layout (artwork beside live lyrics and controls) or a wider Cinema. Fonts are
bundled from `assets/fonts` under the SIL OFL.

The Artists tab mirrors the desktop pages: a grid of round artist photos
(Deezer's public search, cached, with your cover art as the fallback), then
an artist page with Top Songs, Albums and All Songs plus Follow, Play,
Shuffle and Add to Queue. Albums open to their own page.

USB imports now send the info file before the audio, replace stale ones, embed
title, artist, album and cover in converted M4A files, and fall back to
embedded tags or the file name for songs missing from the desktop catalog.

## Pear Music 2.1

Tap the mini player for full-screen artwork, lyrics, the queue or Cinema.
Use the sliders button to open ten-band EQ, presets, speed, pitch and volume.
Lock Screen and Control Center playback use iOS Now Playing. iOS controls
Dynamic Island presentation. No widget extension or additional profile is needed.

Library → Songs searches filenames, titles, artists and albums. Song menus
support favorites, play next, playlist membership and hiding from shuffle.
Create playlists in Library, save the queue, or match a CSV or Spotify JSON
export to audio already on the phone. A multi-playlist JSON file produces
one combined playlist. Replay combines local starts and imported PC counts.

The Linux helper reads the desktop cache index for selected songs and sends
a .pear.json file next to the audio with artwork, play counts, favorites,
LRC and word timings when present. Re-select older imports to add missing
metadata. Existing files are skipped. Phone edits stay on the phone.

## Search and downloads

Search sends the search text to YouTube Music. Tap a result to save and
play, or use the arrow to save only. The links below open external sites.
Keep the app open until the checkmark appears. Download only music you
have permission to save. YouTubeKit extracts compatible audio on the phone.
Service changes, regional availability and account restrictions can prevent
downloads. Opening Lyrics or Cinema without synced lyrics automatically sends the
song title and artist to LRCLIB and saves a matched result on the device.

## Verification

The build runs Swift catalog checks and validates the icon, arm64 executable
and archive. On the iPhone, update in place via iloader. Confirm the Replay
screen says 2.1, then play two tracks, lock the device, test seek and skip,
unplug headphones and inspect the queue. Try a USB track with word timings,
tap a lyric, change EQ, then reopen the app to verify persistence.

## Devices and Listen Together

Use desktop 1.4.0 or later and iPhone 2.4 or later on the same trusted local network. Pairing and audio use unencrypted HTTP. Keep the code private and avoid public Wi-Fi.

1. Open **Settings → Devices → Pair a phone** on the PC.
2. On the iPhone, open **Devices**, allow local network access and select the PC under **Nearby PCs**. On Windows or if the PC isn't listed, enter the address and port shown on the desktop and tap **Connect to address**.
3. Enter the six-digit code within two minutes. Pear Music remembers the PC and can reconnect automatically.
4. Open **PC Library** to copy songs to your iPhone. The copies stay in your library when you disconnect.

The phone now controls the desktop queue. Use the mini player or Devices
sheet to change tracks. The sliders in Devices seek and adjust PC volume.
Previous follows the desktop rule of restarting a track after four seconds.
Select **Listen together** to hear the current track on both devices.
The PC streams audio over the local network. Loading can take several
seconds on each new track. The phone follows the desktop clock and corrects
drift. Move Phone timing to the right if the iPhone is behind. Bluetooth
latency, network delays, iOS suspension and buffering can affect sync.
Keep the app open. The PC's EQ and other output effects aren't transmitted.

Select **This iPhone** to disconnect, or tap a local song to switch to local
playback. Use **Forget** on the phone to clear the saved connection. To revoke access, remove the phone in desktop **Settings → Devices**.

For local iOS builds use Xcode 26.3 or later.

In Songs, tap **… → Edit Song** to fix the artist, album or title, pick a
higher-resolution cover from Photos, or clear a previously incorrect lyric
match. Edits are saved in the phone's metadata file alongside the audio.
Unknown artists are skipped during online lyric lookup. A matching title
and artist are required, with album and playback length used to distinguish
recordings. Tied results with different lyrics are skipped.

## Mixing songs and managing the queue

Open Now Playing and tap the queue. With a different song coming up, tap **Mix** to set the overlap, skip part of the outro or intro, and choose a fade curve for each song. **Preview mix** pauses the player and auditions the overlap at normal speed without changing play counts. Resume playback manually afterward. Save to apply the mix whenever those two files play in that order. **Edit mix → Remove mix** restores the general crossfade setting. A-B loops, repeat-one, remote playback and end-of-song sleep timers take precedence.

Choose **Play next** or **Play last** from a song, album, artist or filtered song list. An existing queue entry moves to the requested position. The queue menu also lets you clear upcoming songs or open **Recently played**. Each track appears once, ordered by most recent play. Clearing this history leaves Replay totals alone.

### Automatic DJ transitions

Open **Now Playing → Sound → Crossfade → DJ transitions** and select **Automatic**. The player reads up to 16 seconds from each local song edge to estimate pulse, silence and energy. Similar pulses favor a bass swap, large tempo changes favor a fading echo, and other pairs can get a filter sweep, rise and drop, or quick cut. Choose a specific style to use it for every unsaved pair. Analysis runs on the phone. Timing is estimated and the songs keep their original tempos.

The overlap slider sets the target duration, rounded to a nearby beat when possible. DJ mode uses six seconds at zero and quick cuts use a short 160 ms blend. Tap **Mix now** in Sound or the forward button beside Edit in the queue to move to the next song immediately. This also works as a one-off automatic mix with DJ mode off. Saved transitions take priority. To disable automatic effects, select **Off**.
