#!/bin/bash
set -eu
cd "$(dirname "$0")"
for tool in cc pkg-config zenity ffmpeg idevice_id; do
    command -v "$tool" >/dev/null || { echo "Missing $tool"; exit 1; }
done
/usr/bin/python3 -c 'import gi; gi.require_version("Gtk", "4.0"); from gi.repository import Gtk; assert hasattr(Gtk, "FileDialog"), "GTK 4.10+ required"'
bin="$HOME/.local/bin"
apps="$HOME/.local/share/applications"
mkdir -p "$bin" "$apps"
cc -O2 -Wall -Wextra send.c -o "$bin/pear-send" $(pkg-config --cflags --libs libimobiledevice-1.0)
install -m755 pear-music-usb "$bin/pear-music-usb"
cat > "$apps/pear-music-usb.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Pear Music USB
Exec="$bin/pear-music-usb"
Icon=multimedia-player
Terminal=false
Categories=AudioVideo;Audio;
DESKTOP
