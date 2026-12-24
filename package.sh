#!/bin/bash
# Builds ThatClip for this system and packs it into dist/ for a release.
set -euo pipefail
cd "$(dirname "$0")"
[ ! -f env.sh ] || source env.sh
rm -rf dist
mkdir -p dist

case "$(uname -s)" in
  Darwin)
    npx --yes @tauri-apps/cli@2 build --bundles app
    tar -czf "dist/thatclip-macos-$(uname -m).tar.gz" -C target/release/bundle/macos ThatClip.app
    ;;
  Linux)
    npx --yes @tauri-apps/cli@2 build --no-bundle
    mkdir dist/thatclip
    cp target/release/thatclip dist/thatclip/
    cp icons/128x128.png dist/thatclip/icon.png
    tar -czf dist/thatclip-linux-x64.tar.gz -C dist thatclip
    rm -r dist/thatclip
    ;;
  *)
    npx --yes @tauri-apps/cli@2 build --bundles nsis
    cp target/release/bundle/nsis/*-setup.exe dist/thatclip-windows-x64-setup.exe
    ;;
esac
ls -lh dist
