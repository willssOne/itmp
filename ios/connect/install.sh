#!/bin/bash
set -eu
cd "$(dirname "$0")"
for tool in openssl ffmpeg qrencode zenity ip; do
    command -v "$tool" >/dev/null || { echo "Missing $tool"; exit 1; }
done
/usr/bin/python3 -c 'import gi; gi.require_version("Gtk", "4.0")'
dir="$HOME/.local/lib/pear-connect"
test -x "$dir/desktop" || { echo 'Run build.sh first'; exit 1; }
install -Dm755 bridge.py "$dir/bridge.py"
mkdir -p "$HOME/.local/share/applications"
cat > "$HOME/.local/share/applications/pear-music-connect.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Pear Music Connect
Comment=Play music on this PC and pair an iPhone
Exec="$dir/bridge.py"
Icon=pear-music
Terminal=false
Categories=AudioVideo;Audio;Player;
DESKTOP
