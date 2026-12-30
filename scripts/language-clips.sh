#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Makes stand-in recordings for the languages example in the Mac's voices: N.wav for line N of the reading list.
#     scripts/language-clips.sh OUT_FOLDER [scripts/bangla-test.txt]
# Lines with Devanagari are read by Lekha (Hindi), lines with Bangla by Piya (Bangla), the rest by Rishi (Indian English).
# A line that is an English sentence and then a Bangla one is also read by Rishi and Piya in turn, as N-two-voices.wav.
# Synthetic voices are not real speakers: use these to try the models, not to choose one.
set -eu
out=$1
list=${2:-"$(dirname "$0")/bangla-test.txt"}
mkdir -p "$out"
# say reads the rest of the list from stdin otherwise
say16() { say -v "$1" --data-format=LEI16@16000 -o "$2" "$3" </dev/null; }

n=0
while IFS= read -r line || [ -n "$line" ]; do
  n=$((n + 1))
  [ -n "$line" ] || continue
  voice=$(printf '%s' "$line" | perl -CS -ne 'print /\p{sc=Deva}/ ? "Lekha" : /\p{sc=Beng}/ ? "Piya" : "Rishi"')
  say16 "$voice" "$out/$n.wav" "$line"
  # English sentence, then Bangla
  english=$(printf '%s' "$line" | perl -CS -ne 'print $1 if /^(\P{sc=Beng}+[.!?])\s+\p{sc=Beng}/')
  if [ -n "$english" ]; then
    say16 Rishi "$out/en.tmp.wav" "$english"
    say16 Piya "$out/bn.tmp.wav" "${line#"$english"}"
    python3 -I -c '
import sys, wave
parts = [wave.open(p) for p in sys.argv[2:]]
with wave.open(sys.argv[1], "wb") as w:
    w.setparams(parts[0].getparams())
    for p in parts:
        w.writeframes(p.readframes(p.getnframes()))
' "$out/$n-two-voices.wav" "$out/en.tmp.wav" "$out/bn.tmp.wav"
    rm "$out/en.tmp.wav" "$out/bn.tmp.wav"
  fi
done < "$list"
