#!/bin/sh
# Pear Music installer for Linux (x86_64): installs one system-wide copy and removes older ones.
#
#     sh scripts/install-linux.sh                         # latest release from GitHub
#     sh scripts/install-linux.sh ./pear-music-linux-x86_64   # a binary you already downloaded
#
# What it does:
#   1. gets the binary (the file you name, or the latest release) and checks it is a real build;
#   2. installs it to $PREFIX/bin/pear-music (default /usr/local, using sudo), with a menu entry
#      and icon under $PREFIX/share;
#   3. installs mpv and curl with your package manager if they are missing;
#   4. removes your older copies: ~/.cargo/bin and ~/.local/bin (pear-music, itmp, and leftover
#      .backup.* / .new / .old files), and points your own menu entry, if you have one, at the new copy.
# Copies installed by a package manager (/usr/bin) are left alone.
#
# Run it as yourself: it asks for your password (sudo) only for the system-wide part. Started
# with sudo or pkexec instead, it still tidies up the home of whoever started it.
# Pear Music keeps updating itself after this; it asks for your password when a new version is out.
# It also downloads yt-dlp and ffmpeg on first launch if they are not installed.
set -eu

REPO="willssOne/itmp"
ASSET="pear-music-linux-x86_64"
PREFIX="${PREFIX:-/usr/local}"
BIN="$PREFIX/bin/pear-music"

say() { printf '%s\n' "$*"; }
die() { printf 'pear-music installer: %s\n' "$*" >&2; exit 1; }

main() {
  [ "$(uname -s)" = Linux ] || die "this installer is for Linux."
  [ "$(uname -m)" = x86_64 ] || die "prebuilt binaries are x86_64 only; build from source instead (see README)."

  if [ "$(id -u)" -eq 0 ]; then
    SUDO=""
    # Started with sudo or pkexec: tidy up the home of the person who ran it.
    who="${SUDO_UID:-${PKEXEC_UID:-}}"
    USER_HOME=""
    [ -n "$who" ] && USER_HOME="$(getent passwd "$who" | cut -d: -f6)"
    XDG_CACHE_HOME=""
  else
    command -v sudo >/dev/null 2>&1 || die "sudo is needed to install to $PREFIX."
    SUDO="sudo"
    USER_HOME="$HOME"
  fi

  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT INT TERM

  # ---- 1. the binary
  src="${1:-}"
  tag=""
  if [ -n "$src" ]; then
    [ -f "$src" ] || die "no such file: $src"
    cp "$src" "$tmp/pear-music"
  else
    command -v curl >/dev/null 2>&1 || die "curl is needed to download Pear Music."
    tag="$(curl -fsSL --max-time 20 -H 'Accept: application/vnd.github+json' \
      "https://api.github.com/repos/$REPO/releases/latest" \
      | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -n1)"
    [ -n "$tag" ] || die "could not find the latest release on GitHub."
    say "Downloading Pear Music $tag..."
    curl -fL --max-time 300 -o "$tmp/pear-music" \
      "https://github.com/$REPO/releases/download/$tag/$ASSET" || die "download failed."
  fi
  size="$(wc -c < "$tmp/pear-music")"
  [ "$size" -gt 1048576 ] || die "that file is too small to be Pear Music."
  [ "$(head -c 4 "$tmp/pear-music" | od -An -c | tr -d ' ')" = '177ELF' ] || die "that file is not a Linux program."
  chmod 755 "$tmp/pear-music"

  # ---- 2. menu entry and icon
  here="$(cd "$(dirname "$0")" 2>/dev/null && pwd || true)"
  if [ -n "$here" ] && [ -f "$here/../assets/pear-music.svg" ]; then
    cp "$here/../assets/pear-music.svg" "$tmp/pear-music.svg"
  elif command -v curl >/dev/null 2>&1; then
    curl -fsSL --max-time 20 -o "$tmp/pear-music.svg" \
      "https://raw.githubusercontent.com/$REPO/${tag:-main}/assets/pear-music.svg" || rm -f "$tmp/pear-music.svg"
  fi
  cat > "$tmp/pear-music.desktop" <<EOF
[Desktop Entry]
Version=1.0
Name=Pear Music
GenericName=Music Player
Comment=Play your music with synced lyrics, Cinema mode and more
Exec=$BIN
Terminal=false
Type=Application
Icon=pear-music
StartupWMClass=pear-music
Categories=AudioVideo;Audio;Player;Music;
Keywords=itmp;music;player;lyrics;
StartupNotify=true
EOF

  say "Installing to $BIN (may ask for your password)..."
  $SUDO install -Dm755 "$tmp/pear-music" "$BIN"
  $SUDO install -Dm644 "$tmp/pear-music.desktop" "$PREFIX/share/applications/pear-music.desktop"
  if [ -f "$tmp/pear-music.svg" ]; then
    $SUDO install -Dm644 "$tmp/pear-music.svg" "$PREFIX/share/icons/hicolor/scalable/apps/pear-music.svg"
    $SUDO gtk-update-icon-cache -q "$PREFIX/share/icons/hicolor" 2>/dev/null || true
  fi
  $SUDO update-desktop-database -q "$PREFIX/share/applications" 2>/dev/null || true

  # ---- 3. tools Pear Music can't download itself: mpv (streams and previews) and curl
  missing=""
  for t in mpv curl; do
    command -v "$t" >/dev/null 2>&1 || missing="$missing $t"
  done
  if [ -n "$missing" ]; then
    say "Installing$missing..."
    if command -v pacman >/dev/null 2>&1; then
      $SUDO pacman -S --needed --noconfirm $missing || failed=1
    elif command -v apt-get >/dev/null 2>&1; then
      { $SUDO apt-get update -qq && $SUDO apt-get install -y $missing; } || failed=1
    elif command -v dnf >/dev/null 2>&1; then
      $SUDO dnf install -y $missing || failed=1
    elif command -v zypper >/dev/null 2>&1; then
      $SUDO zypper --non-interactive install $missing || failed=1
    else
      failed=1
    fi
    [ -z "${failed:-}" ] || say "Could not install$missing. Install it with your package manager: streaming and previews need mpv."
  fi

  # ---- 4. older copies
  if [ -n "$USER_HOME" ]; then
    cargo_bin="${CARGO_HOME:-$USER_HOME/.cargo}/bin"
    if [ -n "$SUDO" ] && [ -f "$cargo_bin/pear-music" ] && command -v cargo >/dev/null 2>&1; then
      cargo uninstall itmp >/dev/null 2>&1 || true
    fi
    for dir in "$cargo_bin" "$USER_HOME/.local/bin"; do
      for f in "$dir/pear-music" "$dir/itmp" "$dir"/pear-music.backup.* "$dir/pear-music.new" "$dir/pear-music.old"; do
        [ -e "$f" ] || [ -L "$f" ] || continue
        [ "$f" = "$BIN" ] && continue
        rm -f "$f" && say "Removed old copy: $f"
      done
    done
    # A menu entry of your own overrides the system one; keep its tweaks, fix its path.
    own="$USER_HOME/.local/share/applications/pear-music.desktop"
    if [ -f "$own" ]; then
      owner="$(stat -c %u:%g "$own")"
      sed -i \
        -e "s#[^ =]*/\.cargo/bin/pear-music#$BIN#g" \
        -e "s#[^ =]*/\.local/bin/pear-music#$BIN#g" "$own"
      [ -n "$SUDO" ] || chown "$owner" "$own"
    fi
    rm -f "${XDG_CACHE_HOME:-$USER_HOME/.cache}/pear-music/update-declined"
  fi

  hash -r 2>/dev/null || true
  found="$(command -v pear-music 2>/dev/null || true)"
  if [ -n "$found" ] && [ "$found" != "$BIN" ]; then
    say "Note: another pear-music at $found comes first in your PATH. Remove it to use $BIN."
  fi
  say "Installed. Run: pear-music"
}

main "$@"
