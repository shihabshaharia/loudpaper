#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Makes the ONNX files sherpa-onnx needs from Mozilla AI's Bangla fine-tune of Whisper large-v3-turbo, which is only
# published for Hugging Face transformers, into models/whisper-turbo-bn-mozilla. Needs uv, about 10 GB free while it
# works (a 3.2 GB download and a Python setup with torch) and ten or so minutes.
#     scripts/export-whisper-bn.sh [WORK_FOLDER]
set -eu
cd "$(dirname "$0")/.."
here=$(pwd)
out=$here/models/whisper-turbo-bn-mozilla
[ -f "$out/turbo-encoder.int8.onnx" ] && { echo "already there: $out"; exit 0; }
work=${1:-${TMPDIR:-/tmp}/whisper-bn-export}
mkdir -p "$work/hf" "$out"

# fetch URL FILE SHA256
fetch() {
  [ -f "$2" ] || { curl -fL --progress-bar "$1" -o "$2.part" && mv "$2.part" "$2"; }
  echo "$3  $2" | shasum -a 256 -c - >/dev/null || { echo "checksum mismatch: $2" >&2; exit 1; }
}
at=https://huggingface.co/mozilla-ai/whisper-large-v3-turbo-bn/resolve/ae19d9c2647ce68383e519b69d535a4d2eae579d
fetch $at/config.json "$work/hf/config.json" 5882b4845095447fd152171f2968f7546a984b9d563ca99a84db4a4d5932b03d
fetch $at/model.safetensors "$work/hf/model.safetensors" \
  33ab68031dcf992096c188a506d3599439cc2f297a9b4a0c634ea22a33009a31
fetch https://raw.githubusercontent.com/k2-fsa/sherpa-onnx/v2.0.4/scripts/whisper/export-onnx.py \
  "$work/sherpa-export-onnx.py" 5e0ddabfac8330ee9aecaba4c1b4286d1cd9f88df4cd30e54706b011bf976e45

[ -d "$work/venv" ] || uv venv -q --python 3.11 "$work/venv"
VIRTUAL_ENV="$work/venv" uv pip install -q openai-whisper onnx onnxruntime safetensors

cd "$work"
"$work/venv/bin/python" -I "$here/scripts/whisper-bn/export.py" "$work/hf" "$work/sherpa-export-onnx.py"
mv turbo-encoder.int8.onnx turbo-decoder.int8.onnx turbo-tokens.txt "$out/"
rm -f turbo-encoder.onnx turbo-encoder.weights turbo-decoder.onnx
echo "done: $out. $work still has the download and the Python setup, 5 GB: delete it when done."
