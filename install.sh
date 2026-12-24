#!/bin/bash
# Installs ThatClip on macOS or Linux. The app downloads its search model when it first opens.
set -euo pipefail

RELEASE="${THATCLIP_RELEASE:-https://github.com/mcaupybugs/ThatClip/releases/latest/download}"
APPS="${THATCLIP_APPS:-/Applications}"
SHARE="${XDG_DATA_HOME:-$HOME/.local/share}"

fail() { echo "ThatClip: $1" >&2; exit 1; }

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

# Downloads one release file, checks it, and unpacks it into $work.
fetch() {
  echo "Downloading ThatClip"
  curl -fL --progress-bar -o "$work/$1" "$RELEASE/$1" || fail "could not download the app."
  curl -fsSL -o "$work/sums" "$RELEASE/SHA256SUMS" || fail "could not download the checksums."
  [ "$(sha256 "$work/$1")" = "$(awk -v file="$1" '$2 == file { print $1 }' "$work/sums")" ] ||
    fail "the app was damaged on the way. Run this again."
  tar -xzf "$work/$1" -C "$work"
}

has_ffmpeg() {
  for tool in ffmpeg ffprobe; do
    command -v "$tool" >/dev/null || [ -x "/opt/homebrew/bin/$tool" ] || [ -x "/usr/local/bin/$tool" ] || return 1
  done
}

install_mac() {
  [ "$(sw_vers -productVersion | cut -d. -f1)" -ge 13 ] || fail "needs macOS 13 or later."
  [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ] || fail "needs a Mac with an Apple chip (M1 or later)."
  [ -w "$APPS" ] || fail "no permission to write to $APPS. Use an administrator account."

  fetch thatclip-macos-arm64.tar.gz
  codesign --verify --deep --strict "$work/ThatClip.app" || fail "the app is damaged."
  if ! has_ffmpeg; then
    if command -v brew >/dev/null; then
      echo "Installing ffmpeg, which ThatClip reads videos with"
      brew install ffmpeg || true
    fi
    has_ffmpeg || later="ThatClip also needs ffmpeg to read videos. Install Homebrew from https://brew.sh, then run: brew install ffmpeg"
  fi
  pkill -f "$APPS/ThatClip.app/Contents/MacOS/" 2>/dev/null || true
  rm -rf "$APPS/ThatClip.app"
  mv "$work/ThatClip.app" "$APPS/ThatClip.app"
  [ -n "${THATCLIP_NO_OPEN:-}" ] || open "$APPS/ThatClip.app"
}

install_linux() {
  [ "$(uname -m)" = x86_64 ] || fail "only 64-bit Intel and AMD computers are supported so far."

  fetch thatclip-linux-x64.tar.gz
  if missing="$(ldd "$work/thatclip/thatclip" | grep 'not found')"; then
    echo "$missing" >&2
    echo "Some system libraries are missing. Install them, then run this again:" >&2
    echo "  Debian, Ubuntu: sudo apt install libwebkit2gtk-4.1-0 gstreamer1.0-libav gstreamer1.0-plugins-good ffmpeg" >&2
    echo "  Fedora:         sudo dnf install webkit2gtk4.1 ffmpeg-free" >&2
    echo "  Arch:           sudo pacman -S webkit2gtk-4.1 ffmpeg" >&2
    exit 1
  fi
  has_ffmpeg || later="ThatClip also needs ffmpeg to read videos. Install the ffmpeg package from your system (on Fedora it is called ffmpeg-free)."
  if command -v gst-inspect-1.0 >/dev/null && ! gst-inspect-1.0 libav >/dev/null 2>&1; then
    later="$later
To play every kind of video inside the app, also install GStreamer's libav package (gstreamer1.0-libav on Debian and Ubuntu)."
  fi
  pkill -f "$SHARE/thatclip/thatclip" 2>/dev/null || true
  mkdir -p "$SHARE/applications" "$HOME/.local/bin"
  rm -rf "$SHARE/thatclip"
  mv "$work/thatclip" "$SHARE/thatclip"
  ln -sf "$SHARE/thatclip/thatclip" "$HOME/.local/bin/thatclip"
  cat > "$SHARE/applications/thatclip.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=ThatClip
Comment=Find a moment in your videos by describing it
Exec="$SHARE/thatclip/thatclip"
Icon=$SHARE/thatclip/icon.png
Categories=AudioVideo;Video;
EOF
  [ -n "${THATCLIP_NO_OPEN:-}" ] || nohup "$SHARE/thatclip/thatclip" >/dev/null 2>&1 &
}

main() {
  later=""
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
  case "$(uname -s)" in
    Darwin) install_mac ;;
    Linux) install_linux ;;
    *) fail "on Windows, use install.ps1 (see the README)." ;;
  esac
  echo
  echo "ThatClip is installed."
  [ -z "$later" ] || echo "$later"
}

main "$@"
