#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Installs Loudpaper, or puts a newer one in place of an older one:
#
#     curl -fsSL https://loudpaper.oclasp.com/install.sh | sh
#
# It downloads the newest Loudpaper from GitHub, checks that it arrived whole and carries Loudpaper's own signature,
# copies it into Applications and opens it. It asks for no password and sends nothing about you or your Mac.
# macOS doesn't stop an app that came this way on its first opening, as it does one downloaded in a browser.
#
# LOUDPAPER_INTO=/some/folder puts it there instead, and doesn't open it.
set -eu

main() {
  releases="https://github.com/shihabshaharia/loudpaper/releases"
  # the key every Loudpaper is signed with: the app itself checks its new versions by it too
  signed='identifier "app.loudpaper.mac" and certificate leaf = H"9ac5b68eb9e226eedb907fb2e3322cb0b2a7ffa5"'

  stop() { printf '\n%s\n' "$1" >&2; exit 1; }

  [ "$(uname -s)" = Darwin ] || stop "Loudpaper is a Mac app, and this isn't a Mac."
  [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ] || stop "Loudpaper needs a Mac with Apple silicon (M1 or newer)."
  macos="$(sw_vers -productVersion)"
  [ "${macos%%.*}" -ge 26 ] || stop "Loudpaper needs macOS 26 or later. This Mac has $macos."

  into="${LOUDPAPER_INTO:-}"
  if [ -z "$into" ]; then
    into=/Applications
    if [ ! -w "$into" ]; then into="$HOME/Applications"; mkdir -p "$into"; fi
  fi
  app="$into/Loudpaper.app"

  version="$(curl -fsSL "$releases.atom" | sed -n 's|.*/releases/tag/v\([0-9][0-9.]*\)".*|\1|p' | sort -t. -k1,1n -k2,2n -k3,3n | tail -1)" || true
  [ -n "$version" ] || stop "GitHub didn't answer. Check your internet and try again."

  if [ -d "$app" ]; then
    have="$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist" 2>/dev/null || echo unknown)"
    if [ "$have" = "$version" ]; then echo "Loudpaper $version is already in $into, and it's the newest."; exit 0; fi
    # it may be taking notes of a call
    if pgrep -qf "^$app/Contents/MacOS/loudpaper"; then stop "Loudpaper is open. Quit it from its menu, then run this again."; fi
  fi

  work="$(mktemp -d "${TMPDIR:-/tmp}/loudpaper.XXXXXX")"
  new="$into/.Loudpaper-new-$$.app"
  old="$into/.Loudpaper-old-$$.app"
  tidy() {
    hdiutil detach "$work/image" -quiet 2>/dev/null || true
    # an older one that was moved aside goes back if the new one didn't take its place
    if [ -d "$old" ] && [ ! -d "$app" ]; then mv "$old" "$app"; fi
    rm -rf "${new:?}" "${old:?}" "${work:?}"
  }
  trap tidy EXIT
  trap 'exit 1' INT TERM HUP

  file="Loudpaper-$version.dmg"
  echo "Downloading Loudpaper ${version}…"
  curl -fL --progress-bar -o "$work/$file" "$releases/download/v$version/$file" || stop "The download stopped. Try again."
  curl -fsSL -o "$work/$file.sha256" "$releases/download/v$version/$file.sha256" || stop "The download stopped. Try again."
  (cd "$work" && shasum -a 256 -c "$file.sha256" >/dev/null 2>&1) || stop "The download didn't arrive whole. Try again."

  mkdir "$work/image"
  hdiutil attach "$work/$file" -nobrowse -readonly -noautoopen -mountpoint "$work/image" -quiet || stop "The download couldn't be opened."
  codesign --verify --deep --strict -R="$signed" "$work/image/Loudpaper.app" 2>/dev/null \
    || stop "This isn't signed as Loudpaper, so it wasn't installed. Please report it: https://github.com/shihabshaharia/loudpaper/issues"
  ditto "$work/image/Loudpaper.app" "$new" || stop "Loudpaper couldn't be copied into $into."
  if [ -d "$app" ]; then
    mv "$app" "$old" 2>/dev/null || stop "macOS didn't let the Terminal replace the older Loudpaper. Open Loudpaper: it updates itself."
  fi
  mv "$new" "$app" || stop "Loudpaper couldn't be put in $into."

  echo "Loudpaper $version is in $into."
  if [ -z "${LOUDPAPER_INTO:-}" ]; then
    open "$app"
    echo "It's open now: follow its setup."
  fi
}

# all of it is here before any of it runs
main
