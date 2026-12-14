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

## Start from Linux

1. Install usbmuxd (on Arch, `sudo pacman -S --needed usbmuxd`). Get
   [iloader](https://github.com/nab138/iloader/releases/latest) for your
   architecture (`uname -m`). On x86_64 use the amd64 AppImage, run
   `chmod +x iloader-linux-amd64.AppImage`, then `./iloader-linux-amd64.AppImage`.
2. Install LocalDevVPN from the App Store on the iPhone. Unlock the phone,
   connect by USB with a data cable and trust the computer. If detection
   fails, reconnect and check `systemctl status usbmuxd`.
3. Sign in locally in iloader, select the phone and choose **Install SideStore
   (Stable)**. Keep account information and device pairing files private.
4. Under Settings → General → VPN & Device Management trust your developer
   profile. Follow restart prompts. Enable Developer Mode under Privacy &
   Security and confirm after reboot. See the [official installation guide](https://docs.sidestore.io/docs/installation/install.html)
   for version-specific prompts.
5. Join Wi-Fi, connect LocalDevVPN, open SideStore and sign in with the same
   account. In My Apps tap SideStore's days remaining to refresh it **before**
   adding Pear Music. If asked to revoke a certificate, consider other apps
   signed with it before proceeding.
6. In My Apps tap **+**, choose PearMusic.ipa from Files and let SideStore
   sign and install it. For updates install over the existing app with the
   same account. Deleting the app can erase imported music.

## Refresh and check playback

Free account signatures last seven days. On Wi-Fi with LocalDevVPN connected,
use **My Apps → Refresh All** every few days and verify both expiry counters
reset. If SideStore expires, reinstall it via iloader with the same account
and refresh again. See the [SideStore FAQ](https://docs.sidestore.io/docs/faq.html).

Tap **+** in Pear Music and select two MP3 or AAC M4A files. Tap the first
title, try pause, seek and skip, then lock the phone and check background
playback and automatic advance. Reopen after quitting to check persistence.
Swipe to delete an imported copy. Duplicate filenames are rejected, so
rename the second file in Files before importing it.
