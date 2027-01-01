#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Builds "dist/Loudpaper Test.app", a copy to try beside the installed Loudpaper. It never touches the installed one:
# it has its own identifier, its own folder ("Loudpaper Test") for settings, words, notes and models, and its own log.
# The first time, it starts with the installed one's settings, words and models. The models are copied as APFS clones,
# which take no space. It looks for no new versions and isn't counted.
set -eu
cd "$(dirname "$0")/.."
root="$PWD"
free=$(df -g . | tail -1 | awk '{print $4}')
if [ "$free" -lt 4 ]; then echo "only $free GB free: this build needs about 2, and 2 to spare" >&2; exit 1; fi
app="$root/dist/Loudpaper Test.app"
if pgrep -f "$app/Contents/MacOS/loudpaper" > /dev/null; then echo "quit Loudpaper Test first" >&2; exit 1; fi

key="${LOUDPAPER_KEY:-$HOME/Loudpaper signing key}"
keychain="$HOME/Library/Keychains/loudpaper-signing.keychain-db"
sign="$(sed -n 's/^const SIGNED_WITH: &str = "\(.*\)";/\1/p' crates/app/src/updates/place.rs)"
printf 'unlock-keychain -p %s "%s"\n' "$(cat "$key/password.txt")" "$keychain" | security -i > /dev/null
export LOUDPAPER_KEYCHAIN="$keychain"

# Apple's compiler: transcribe.cpp's Metal code needs it
export CC=/usr/bin/clang CXX=/usr/bin/clang++ MACOSX_DEPLOYMENT_TARGET=26.0 CARGO_INCREMENTAL=0
PATH="$HOME/.cargo/bin:$PATH" cargo build --offline --release -p voice-app -p voice-mcp

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
for program in loudpaper loudpaper-mcp; do
  cp "target/release/$program" "$app/Contents/MacOS/"
  strip -x "$app/Contents/MacOS/$program" 2>/dev/null
done
cp LICENSE NOTICE THIRD_PARTY_NOTICES.md licenses/*.txt licenses/*.md crates/app/icon/Loudpaper.icns "$app/Contents/Resources/"
awk "/^<\?xml/ {on=1} /^P\$/ {on=0} on" scripts/bundle-mac.sh > "$app/Contents/Info.plist"
plutil -replace CFBundleIdentifier -string app.loudpaper.test "$app/Contents/Info.plist"
plutil -replace CFBundleName -string "Loudpaper Test" "$app/Contents/Info.plist"
scripts/bundle-llama.sh "$app" "$sign"
codesign --force --timestamp=none --keychain "$keychain" --sign "$sign" "$app/Contents/MacOS/loudpaper-mcp"
codesign --force --timestamp=none --keychain "$keychain" --sign "$sign" "$app"
codesign --verify --deep --strict "$app"
# the app looks for exactly this to know it's the test copy, and not to use the real one's folder
grep -q '<string>app.loudpaper.test</string>' "$app/Contents/Info.plist"

data="$HOME/Library/Application Support"
mine="$data/Loudpaper Test"
if [ ! -d "$mine" ]; then
  mkdir -p "$mine"
  cp -Rc "$data/Loudpaper/Models" "$mine/Models"
  for words in "$data/Loudpaper/words.txt"; do [ ! -f "$words" ] || cp "$words" "$mine/"; done
  # as it was set up, but not what two open at once would both do, or what belongs to the real one
  grep -vE '^(wake word on|offer notes for calls|look for new versions|update by itself|calendar on home|minutes to remind before meetings|count down to meetings|tidy dictations|ai apps can read meetings|another ai app can read meetings|ask how dictations went|keep audio of meetings|days to keep the sound of meetings|summaries by|summaries written by|summaries written there since|questions answered by|english is read by) =' \
    "$data/Loudpaper/settings.txt" > "$mine/settings.txt"
  cat >> "$mine/settings.txt" <<'S'
wake word on = no
offer notes for calls = no
look for new versions = no
update by itself = no
calendar on home = no
minutes to remind before meetings = 0
count down to meetings = no
ask how dictations went = no
english is read by = cohere
S
fi
cohere="cohere-transcribe-2.0-nano"
[ -d "$mine/Models/$cohere" ] || cp -Rc "models/$cohere" "$mine/Models/$cohere"
echo "built $app"
