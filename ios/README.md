# Pear Music for iPhone

Requires iOS 17 or later. This standalone SwiftUI player imports local audio.
It does not sync the desktop database or play protected subscription downloads.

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

Install the iPhone app update (1.1 or later) and open it once. On Arch,
install libimobiledevice, usbmuxd, libplist, gcc, pkgconf, python, python-gobject, gtk4, ffmpeg
and zenity. Run `bash ios/linux/install.sh` once from this checkout.

1. Connect one unlocked, trusted iPhone by USB.
2. Launch **Pear Music USB** on Linux. Search your desktop tracks, tick
   songs and press **Send to iPhone**. Other files opens a file picker.
3. Return to Library on the phone. Version 1.2 checks for new songs every
   three seconds while active. On 1.1 tap the computer icon and Refresh library.

The helper copies to Documents/Music and skips existing names. WebM, Opus,
Ogg, WMA, MKA, MP4 and MKV audio is converted to AAC in a temporary M4A
file. Originals stay on the PC. This is a one-way copy, with no deletion
or automatic synchronization. The + button also imports audio from Files.

## Search

Library matches words in filenames. Online sends the search text to YouTube
Music after a short pause and opens results in its web player. Streaming
depends on availability and account restrictions. The search endpoint is
unofficial and may change. The links below the results open the same query
on YouTube Music or SoundCloud.

Tap the down arrow beside a song you have permission to download. Keep
Pear Music open until you see a checkmark. The app uses YouTubeKit locally
to find compatible MP4 audio, verifies playback and saves an M4A in Library.
Some tracks may be unavailable, restricted or incompatible. Use USB for
your own local copies if the service does not provide a playable stream.
