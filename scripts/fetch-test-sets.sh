#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Downloads the test parts of public speech data sets into datasets/ (gitignored), to measure telling languages apart
# and reading them on many voices instead of one. None needs an account. About 2.9 GB to download; archives are
# deleted once unpacked. Pass a set's short name to fetch only that one.
#
#   fleurs-bn, fleurs-hi, fleurs-en  Google FLEURS test, read Wikipedia sentences, India's Bangla and Hindi and US
#                                    English, with the text (CC BY 4.0)
#   subakko                          SUBAK.KO test, first of five parts: Bangladeshi standard Bangla, with the text
#                                    (CC BY 4.0)
#   mucs-bn-en, mucs-hi-en           MUCS 2021 code-switching test (OpenSLR 104): Bangla and Hindi spoken tutorials
#                                    full of English words, with the text (CC BY-SA 4.0)
#   commands                         Google Speech Commands v0.02 test: one English word a clip, 1 s (CC BY 4.0)
set -eu
cd "$(dirname "$0")/.."
mkdir -p datasets
want() { [ -z "${1:-}" ] || [ "$1" = "$2" ]; }
only="${1:-}"
hf=https://huggingface.co/datasets
get() { # URL FILE
  [ -f "$2" ] || { curl -fL --progress-bar "$1" -o "$2.part" && mv "$2.part" "$2"; }
  echo "${2##*/}: $(shasum -a 256 "$2" | cut -d' ' -f1)"
}
unpack() { # ARCHIVE DIR
  mkdir -p "$2" && tar xzf "$1" -C "$2" && rm "$1"
}

for l in bn hi en; do
  code=${l}_in; [ $l = en ] && code=en_us
  if want "$only" fleurs-$l && [ ! -d datasets/fleurs-$l ]; then
    mkdir -p datasets/fleurs-$l
    get $hf/google/fleurs/resolve/main/data/$code/test.tsv datasets/fleurs-$l/test.tsv
    get $hf/google/fleurs/resolve/main/data/$code/audio/test.tar.gz datasets/fleurs-$l.tar.gz
    unpack datasets/fleurs-$l.tar.gz datasets/fleurs-$l
  fi
done
if want "$only" subakko && [ ! -d datasets/subakko ]; then
  mkdir -p datasets/subakko
  get $hf/SUST-CSE-Speech/SUBAK.KO/resolve/main/data/test-00000-of-00005.parquet datasets/subakko/test-0.parquet
fi
for pair in Bengali-English Hindi-English; do
  short=mucs-bn-en; [ $pair = Hindi-English ] && short=mucs-hi-en
  if want "$only" $short && [ ! -d datasets/$short ]; then
    get https://www.openslr.org/resources/104/${pair}_test.tar.gz datasets/$short.tar.gz
    unpack datasets/$short.tar.gz datasets/$short
  fi
done
if want "$only" commands && [ ! -d datasets/commands ]; then
  get http://download.tensorflow.org/data/speech_commands_test_set_v0.02.tar.gz datasets/commands.tar.gz
  unpack datasets/commands.tar.gz datasets/commands
fi
