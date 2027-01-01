#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Downloads the speech models into models/ (about 830 MB to download, more once unpacked).
# Pass "small" to fetch only the silence filter and wake-word model (about 18 MB), or "compare" to also fetch the
# multilingual model that the compare example tests against (about 490 MB more).
set -eu
cd "$(dirname "$0")/.."
mkdir -p models
base=https://github.com/k2-fsa/sherpa-onnx/releases/download

# fetch URL SHA256 ("-" where the publisher gives no checksum)
fetch() {
  file="models/${1##*/}"
  [ -f "$file" ] || { curl -fL --progress-bar "$1" -o "$file.part" && mv "$file.part" "$file"; }
  if [ "$2" = "-" ]; then
    echo "no published checksum for ${file##*/}: $(shasum -a 256 "$file" | cut -d' ' -f1)"
  elif ! echo "$2  $file" | shasum -a 256 -c - >/dev/null; then
    echo "checksum mismatch: $file" >&2; exit 1
  fi
}
unpack() { tar xjf "models/$1" -C models && rm "models/$1"; }

[ -f models/silero_vad.onnx ] || \
  fetch $base/asr-models/silero_vad.onnx 9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6

# telling voices apart in meeting notes: NVIDIA's TitaNet small, under the NeMo Toolkit's licence per its NGC page
# (no published checksum; this is the one tested)
[ -f models/nemo_en_titanet_small.onnx ] || \
  fetch $base/speaker-recongition-models/nemo_en_titanet_small.onnx ad4a1802485d8b34c722d2a9d04249662f2ece5d28a7a039063ca22f515a789e

kws=sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01
[ -d models/$kws ] || { fetch $base/kws-models/$kws.tar.bz2 -; unpack $kws.tar.bz2; }

[ "${1:-}" = small ] && exit 0

# what English is read with: Cohere Transcribe 2.0 Nano (Apache-2.0), packed for transcribe.cpp by Handy Computer
cohere=cohere-transcribe-2.0-nano
[ -f models/$cohere/$cohere-Q4_K_M.gguf ] || {
  fetch https://huggingface.co/handy-computer/$cohere-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11/$cohere-Q4_K_M.gguf \
    96685bb54510d43e6cd7c729d02931a232466721cc4de3cec5d5d4f3438bcf81
  mkdir -p models/$cohere && mv models/$cohere-Q4_K_M.gguf models/$cohere/
}

parakeet() {
  [ -d "models/$1" ] || { fetch "$base/asr-models/$1.tar.bz2" "$2"; unpack "$1.tar.bz2"; }
}
parakeet sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8 6fc4426b54aa549a0019b8a75b8dea59164e71790a37ac56a045ad57f915f714
[ "${1:-}" = compare ] || exit 0
parakeet sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8 1495e91b59d7fc53ddca91f3431758ec99f8fa253fdb0e1e851be0f72b14b0f9
