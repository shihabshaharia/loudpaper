#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Packs an app into a disk image that opens as a drag-and-drop window.   scripts/dmg-window.sh App.app out.dmg [volume icon.icns]
# How the window looks is in scripts/installer: its picture, and layout.py for its size and where the icons are.
set -eu
app="$1"; image="$2"; icon="${3:-}"
here="$(cd "$(dirname "$0")" && pwd)"
file="$(basename "$app")"; name="${file%.app}"
[ ! -e "/Volumes/$name" ] || { echo "eject the disk image named $name first" >&2; exit 1; }
work="$(mktemp -d)"
trap 'hdiutil detach -quiet "/Volumes/$name" 2>/dev/null || true; rm -rf "${work:?}"' EXIT

mkdir -p "$work/in/.background"
ditto "$app" "$work/in/$file"
ln -s /Applications "$work/in/Applications"
cp "$here/installer/background.tiff" "$work/in/.background/"
hdiutil create -quiet -volname "$name" -srcfolder "$work/in" -fs HFS+ -format UDRW "$work/rw.dmg"
hdiutil attach -quiet -noautoopen -nobrowse "$work/rw.dmg"
[ -z "$icon" ] || { cp "$icon" "/Volumes/$name/.VolumeIcon.icns"; SetFile -a C "/Volumes/$name"; }

python3 "$here/installer/layout.py" "/Volumes/$name" "$file"
sync; rm -rf "/Volumes/$name/.fseventsd" "/Volumes/$name/.Trashes"
hdiutil detach -quiet "/Volumes/$name" || { sleep 3; hdiutil detach -quiet "/Volumes/$name"; }
rm -f "$image"
hdiutil convert -quiet "$work/rw.dmg" -format ULFO -o "$image"
