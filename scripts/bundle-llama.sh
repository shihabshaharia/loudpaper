#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Puts Homebrew's llama-server, the program that runs the summary model, inside APP with every library it needs, so a
# Mac without Homebrew writes summaries too: scripts/bundle-llama.sh APP SIGNATURE ("-" is ad hoc).
#
# Everything goes in APP/Contents/Helpers/llama, each file pointing at the others beside it. ggml looks for its CPU and
# Metal parts in a folder written into it when Homebrew built it, and then beside the program. That folder is written
# over with one that can't exist (/dev/null/...), the same length, so this copy only ever uses its own: on a Mac with
# Homebrew it would otherwise load Homebrew's parts against its own libraries.
set -eu
app="$1"
sign="$2"
server="$(readlink -f /opt/homebrew/bin/llama-server 2>/dev/null || true)"
if [ ! -x "$server" ]; then
  echo "no llama-server in Homebrew: summaries need it installed on each Mac (brew install llama.cpp)" >&2
  exit 0
fi
ggml="$(readlink -f /opt/homebrew/opt/ggml)"
out="$app/Contents/Helpers/llama"
rm -rf "$out"
mkdir -p "$out"

# the program, its libraries, theirs in turn, and ggml's parts
cp "$server" "$out/llama-server"
cp "$ggml"/libexec/libggml-*.so "$out/"
# the libraries a file asks for that aren't macOS's own, by where they are
wants() { otool -L "$1" | tail -n +2 | awk '{print $1}' | grep -vE '^(/System/|/usr/lib/)' || true; }
# where @rpath/NAME is for one of them: beside llama.cpp's own, or ggml's
found() {
  case "$1" in
    @rpath/*) for dir in "$(dirname "$server")/../lib" "$ggml/lib"; do
                [ -f "$dir/${1#@rpath/}" ] && { readlink -f "$dir/${1#@rpath/}"; return; }
              done
              echo "can't find $1" >&2; exit 1 ;;
    *) readlink -f "$1" ;;
  esac
}
again=yes
while [ "$again" = yes ]; do
  again=no
  for file in "$out"/*; do
    for lib in $(wants "$file"); do
      name="${lib##*/}"
      if [ ! -f "$out/$name" ]; then
        cp "$(found "$lib")" "$out/$name"
        chmod u+w "$out/$name"
        again=yes
      fi
    done
  done
done

# each points at the others beside it, and at nothing in Homebrew
for file in "$out"/*; do
  chmod u+w "$file"
  for lib in $(wants "$file"); do
    install_name_tool -change "$lib" "@loader_path/${lib##*/}" "$file" 2>/dev/null
  done
  case "$file" in *.dylib) install_name_tool -id "@loader_path/${file##*/}" "$file" 2>/dev/null ;; esac
  for path in $(otool -l "$file" | awk '/LC_RPATH/ {getline; getline; print $2}'); do
    install_name_tool -delete_rpath "$path" "$file" 2>/dev/null
  done
done
install_name_tool -add_rpath @loader_path "$out/llama-server"

# ggml's folder for its parts, written over
python3 -I - "$out/libggml.0.dylib" "$ggml/libexec" <<'PY'
import sys
path, old = sys.argv[1], sys.argv[2].encode()
data = open(path, "rb").read()
if data.count(old) != 1:
    sys.exit(f"ggml's folder for its parts is in {path} {data.count(old)} times, not once")
new = (b"/dev/null/" + b"x" * len(old))[: len(old)]
open(path, "wb").write(data.replace(old, new))
PY

if otool -L "$out"/* | grep -q /opt/homebrew; then
  echo "something in $out still points into Homebrew" >&2
  exit 1
fi
for file in "$out"/*; do
  codesign --force --timestamp=none ${LOUDPAPER_KEYCHAIN:+--keychain "$LOUDPAPER_KEYCHAIN"} --sign "$sign" "$file"
done

# their licences: llama.cpp and ggml are MIT, OpenSSL Apache-2.0, LLVM's OpenMP Apache-2.0 with LLVM's exceptions
licences="$app/Contents/Resources/llama-licences"
mkdir -p "$licences"
cp "$(dirname "$server")/../LICENSE" "$licences/llama.cpp-LICENSE" 2>/dev/null || true
cp "$ggml/LICENSE" "$licences/ggml-LICENSE" 2>/dev/null || true
cp "$(readlink -f /opt/homebrew/opt/openssl@3)/LICENSE.txt" "$licences/openssl-LICENSE.txt" 2>/dev/null || true
cp "$(readlink -f /opt/homebrew/opt/libomp)/LICENSE.TXT" "$licences/libomp-LICENSE.txt" 2>/dev/null || true
echo "llama-server and $(($(ls "$out" | wc -l) - 1)) libraries in $out"
