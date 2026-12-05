#!/usr/bin/env bash
set -euo pipefail

OUT_DIR="${1:-/tmp/sdm-snaps}"
BIN="${SDM_BIN:-./target/debug/simple-download-manager}"

mkdir -p "$OUT_DIR"

if [[ ! -x "$BIN" ]]; then
  cargo build -p sdm-app
fi

snap() {
  local name="$1"
  shift
  echo "Snapping $name..."
  "$BIN" --snap "$OUT_DIR/$name.png" --settle --scale 2 "$@"
}

# Main window with the HTTP inspector
snap downloads-light --scene downloads-light --theme light --size 1440x900 --chrome
snap downloads-dark --scene downloads-dark --theme dark --size 1440x900 --chrome

# Main window with the torrent inspector
snap torrent-drawer-light --scene torrent-drawer-light --theme light --size 1440x900 --chrome
snap torrent-drawer-dark --scene torrent-drawer-dark --theme dark --size 1440x900 --chrome

# Main window with a finished download
snap finished-drawer-light --scene finished-drawer-light --theme light --size 1440x900 --chrome
snap finished-drawer-dark --scene finished-drawer-dark --theme dark --size 1440x900 --chrome

# Main window with the inspector closed
snap table-wide-light --scene table-wide-light --theme light --size 1440x900 --chrome
snap table-wide-dark --scene table-wide-dark --theme dark --size 1440x900 --chrome

# Add download sheet
snap add-download-light --scene add-download-light --theme light --size 1440x900 --chrome
snap add-download-dark --scene add-download-dark --theme dark --size 1440x900 --chrome

# Add torrent sheet
snap add-torrent-light --scene add-torrent-light --theme light --size 1440x900 --chrome
snap add-torrent-dark --scene add-torrent-dark --theme dark --size 1440x900 --chrome

# Refresh link sheet
snap refresh-link-light --scene refresh-link-light --theme light --size 1440x900 --chrome
snap refresh-link-dark --scene refresh-link-dark --theme dark --size 1440x900 --chrome

# Settings window: all 5 tabs in light and dark
for tab in general categories browsers torrents queues; do
  snap "settings-${tab}-light" --window settings --scene "settings-${tab}-light" --theme light --size 600x700 --chrome
  snap "settings-${tab}-dark" --window settings --scene "settings-${tab}-dark" --theme dark --size 600x700 --chrome
done

# Menu bar panel
snap menubar-light --window menubar --scene menubar-light --theme light --size 300x282
snap menubar-dark --window menubar --scene menubar-dark --theme dark --size 300x282

echo "All 26 headless snaps written to $OUT_DIR"
