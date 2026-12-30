#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Makes the clips for the vocab_eval example: each vocabulary word in a sentence, in two of the Mac's voices.
#     scripts/vocab-clips.sh OUT_FOLDER VOCAB.txt...
set -eu
out=$1; shift
mkdir -p "$out"
cat "$@" | awk -F'|' '{ gsub(/^ +| +$/, "", $1); print NR-1 "\t" $1 }' | while IFS="$(printf '\t')" read -r n word; do
  for voice in Samantha Rishi; do
    [ -f "$out/$n-$voice.wav" ] || printf '%s\0%s\0%s\0' "$voice" "$out/$n-$voice.wav" "I was talking about $word yesterday."
  done
done | xargs -0 -n 3 -P 8 sh -c 'say -v "$0" --data-format=LEI16@16000 -o "$1" "$2"'
