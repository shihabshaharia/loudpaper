#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Builds the Loudpaper that other people download: dist/Loudpaper-VERSION.dmg. It never touches the copy in Applications.
#
# Unlike scripts/bundle-mac.sh: optimised, without the testing items, with nothing in it that names this Mac or its
# owner, and with its own bundle identifier. There's no paid Apple membership yet, so people have to allow it the first
# time in System Settings > Privacy & Security > Open Anyway. Stops if a check of the finished app fails.
#
# It's signed with Loudpaper's own key, the same for every version: that's how the app knows a new version is really
# ours (SIGNED_WITH in crates/app/src/updates/place.rs), and how macOS knows it's the same app and keeps Accessibility
# allowed. The key can't be made again: with another one, nobody gets new versions by themselves. It's in a keychain of
# its own, with a copy in LOUDPAPER_KEY, by default "~/Loudpaper signing key", which never goes into this repository.
set -eu
cd "$(dirname "$0")/.."
root="$PWD"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
free=$(df -g . | tail -1 | awk '{print $4}')
if [ "$free" -lt 2 ]; then echo "only $free GB free: a release build needs about 2" >&2; exit 1; fi

# what's new is written, and is in the README, the release notes and on the website
python3 scripts/whats-new.py --check >&2
python3 scripts/credits.py --check >&2

# looked for before anything is built
key="${LOUDPAPER_KEY:-$HOME/Loudpaper signing key}"
keychain="$HOME/Library/Keychains/loudpaper-signing.keychain-db"
sign="$(sed -n 's/^const SIGNED_WITH: &str = "\(.*\)";/\1/p' crates/app/src/updates/place.rs)"
if [ ! -f "$keychain" ] || [ ! -f "$key/password.txt" ]; then
  echo "Loudpaper's signing key isn't on this Mac. Put its copy back in $key, then make the keychain from it:" >&2
  echo "security create-keychain, and security import Loudpaper.p12 -T /usr/bin/codesign" >&2
  exit 1
fi
# through standard input, so the password is on no command line
printf 'unlock-keychain -p %s "%s"\n' "$(cat "$key/password.txt")" "$keychain" | security -i > /dev/null
security find-identity "$keychain" | grep -qi "$sign" || { echo "the keychain has another key than the app expects" >&2; exit 1; }
export LOUDPAPER_KEYCHAIN="$keychain"

# Apple's compiler, whatever the shell has chosen; paths in panics and logs without the folders of this Mac
unset CC CXX
export MACOSX_DEPLOYMENT_TARGET=26.0
export CARGO_INCREMENTAL=0
export RUSTFLAGS="--remap-path-prefix=$HOME=~ --remap-path-prefix=$root=loudpaper"
export CFLAGS="-ffile-prefix-map=$HOME=~" CXXFLAGS="-ffile-prefix-map=$HOME=~"
PATH="$HOME/.cargo/bin:$PATH" cargo build --release -p voice-app -p voice-mcp

dist="$root/dist"
app="$dist/Loudpaper.app"
mkdir -p "$dist"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
for program in loudpaper loudpaper-mcp; do
  cp "target/release/$program" "$app/Contents/MacOS/"
  strip -x "$app/Contents/MacOS/$program" 2>/dev/null
done
cp LICENSE NOTICE THIRD_PARTY_NOTICES.md licenses/*.txt licenses/*.md crates/app/icon/Loudpaper.icns "$app/Contents/Resources/"
# the same Info.plist as the copy for this Mac, but for who it is and its version
awk "/^<\?xml/ {on=1} /^P\$/ {on=0} on" scripts/bundle-mac.sh > "$app/Contents/Info.plist"
plutil -replace CFBundleIdentifier -string "${LOUDPAPER_ID:-app.loudpaper.mac}" "$app/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Contents/Info.plist"
scripts/bundle-llama.sh "$app" "$sign"
codesign --force --timestamp=none --keychain "$keychain" --sign "$sign" "$app/Contents/MacOS/loudpaper-mcp"
codesign --force --timestamp=none --keychain "$keychain" --sign "$sign" "$app"

# nothing about this Mac or its owner, no library from outside the app or macOS, and nothing newer than macOS 26.0
wrong=""
[ -x "$app/Contents/Helpers/llama/llama-server" ] || wrong="$wrong\nllama-server is missing"
# but for the address people report problems at, whose owner may have the same name
found=$(find "$app" -type f -exec perl -0777 -ne \
  'BEGIN { $home = shift; $name = shift } print "$ARGV\n" if /\Q$home\E|(?<!https:\/\/github\.com\/)\Q$name\E/' "$HOME" "$(id -un)" {} +)
[ -z "$found" ] || wrong="$wrong\nthis Mac's owner is named in: $found"
for file in "$app"/Contents/MacOS/* "$app"/Contents/Helpers/llama/*; do
  outside=$(otool -L "$file" | tail -n +2 | awk '{print $1}' | grep -vE '^(/System/|/usr/lib/|@loader_path/)' || true)
  [ -z "$outside" ] || wrong="$wrong\n${file##*/} needs $outside"
  needs=$(otool -l "$file" | awk '/minos/ {print $2; exit}')
  [ "${needs%%.*}" -lt 26 ] || [ "$needs" = 26.0 ] || wrong="$wrong\n${file##*/} needs macOS $needs"
done
# as the app checks a new version before it puts it in place
ours="identifier \"$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")\" and certificate leaf = H\"$sign\""
codesign --verify --deep --strict -R="$ours" "$app" || wrong="$wrong\nit isn't signed as the app expects"
if [ -n "$wrong" ]; then printf "not fit to give out:$wrong\n" >&2; exit 1; fi

# the disk image: a window to drag the app into Applications in, with how to open it the first time
image="$dist/Loudpaper-$version.dmg"
rm -f "$image"
scripts/dmg-window.sh "$app" "$image" crates/app/icon/Loudpaper.icns
rm -rf "$app"
(cd "$dist" && shasum -a 256 "${image##*/}" > "${image##*/}.sha256")
echo "built $image, $(du -h "$image" | cut -f1)"
