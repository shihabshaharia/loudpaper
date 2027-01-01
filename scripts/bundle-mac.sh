#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Builds Loudpaper.app for this Mac and puts it in Applications, in place of the one there, to run and test here. Not for
# giving to others: it reads the speech models from this repo's models/ folder, and an Apple Development signature has
# its owner's email address in it.
#
# macOS ties permissions to the signature. Signed with an Apple Development certificate, the app keeps Accessibility
# between builds. Without one it is signed ad hoc and loses it each time. LOUDPAPER_SIGN picks the certificate; "-" is
# ad hoc.
set -eu
cd "$(dirname "$0")/.."
sign="${LOUDPAPER_SIGN:-$(security find-identity -v -p codesigning | awk '/"Apple Development/ { print $2; exit }')}"
# found before anything is built or replaced: a certificate lasts a year, and once it had run out the app was signed ad
# hoc without a word, and lost its permissions
if [ -z "$sign" ]; then
  echo "No valid Apple Development certificate, so the app would lose Accessibility and the rest. Renew it in Xcode," >&2
  echo "Settings, Accounts, Manage Certificates; or LOUDPAPER_SIGN=- to sign ad hoc and allow them again." >&2
  exit 1
fi
PATH="$HOME/.cargo/bin:$PATH" cargo build -p voice-app -p voice-mcp
app="target/Loudpaper.app"
# A copy that's still open when its files change may lose the right to paste without noticing.
if pkill -x loudpaper || pkill -x voice-app; then echo "closed the running copy"; sleep 1; fi
installed="/Applications/Loudpaper.app"
# only ever this app is replaced there
if [ -e "$installed" ] && ! grep -q '<string>local.voice-app</string>' "$installed/Contents/Info.plist"; then
  echo "$installed is something else: left alone" >&2
  exit 1
fi
rm -rf "$app" "target/Voice App.app"
mkdir -p "$app/Contents/MacOS"
cp target/debug/loudpaper "$app/Contents/MacOS/"
# what AI apps start to read the meetings, beside the app so it finds it
cp target/debug/loudpaper-mcp "$app/Contents/MacOS/"
# the licence, and everyone else's whose work ships inside it
mkdir -p "$app/Contents/Resources"
cp LICENSE NOTICE THIRD_PARTY_NOTICES.md licenses/yogurt-MIT.txt licenses/hex-MIT.txt licenses/lucide-ISC.txt licenses/hanken-grotesk-OFL.txt licenses/besley-OFL.txt licenses/logos.md licenses/THIRD-PARTY-CRATES.md crates/app/icon/Loudpaper.icns "$app/Contents/Resources/"
cat > "$app/Contents/Info.plist" <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>loudpaper</string>
  <!-- kept from before the name: macOS ties the microphone and Accessibility to it -->
  <key>CFBundleIdentifier</key><string>local.voice-app</string>
  <key>CFBundleIconFile</key><string>Loudpaper</string>
  <key>CFBundleName</key><string>Loudpaper</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.2.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>26.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>To turn what you say into text. Sound never leaves this computer.</string>
  <key>NSCalendarsFullAccessUsageDescription</key><string>To show your next meetings on Home. Loudpaper only reads your calendar, and never changes it.</string>
  <key>NSAppleEventsUsageDescription</key><string>To quit and reopen Claude after connecting it to your meetings, so it sees Loudpaper. Nothing leaves this computer.</string>
  <key>NSAudioCaptureUsageDescription</key><string>For meeting notes: to write down what the other side of a call says. Sound never leaves this computer.</string>
</dict>
</plist>
P
# the program that runs the summary model, with its libraries, so Homebrew isn't needed
scripts/bundle-llama.sh "$app" "${sign:--}"
codesign --force --timestamp=none --sign "${sign:--}" "$app/Contents/MacOS/loudpaper-mcp"
codesign --force --timestamp=none --sign "${sign:--}" "$app"
# one copy only: with two, Spotlight shows both, and macOS may open the older one
rm -rf "$installed"
mv "$app" "$installed"
echo "built $installed"
