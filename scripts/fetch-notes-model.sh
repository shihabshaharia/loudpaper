#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Downloads the model that writes meeting summaries and answers questions into models/ (about 3.4 GB).
# Google's Gemma 4 E2B, instruction-tuned, quantized to 4 bits by Google; Apache-2.0, no login needed.
# The file, address and checksum are the ones in Yogurt's model catalogue (catalog/catalog.json, "gemma-4-e2b").
set -eu
cd "$(dirname "$0")/.."
mkdir -p models

# fetch URL SHA256
fetch() {
  file="models/${1##*/}"
  [ -f "$file" ] || { curl -fL --progress-bar "$1" -o "$file.part" && mv "$file.part" "$file"; }
  if ! echo "$2  $file" | shasum -a 256 -c - >/dev/null; then
    echo "checksum mismatch: $file" >&2; exit 1
  fi
}

fetch https://huggingface.co/google/gemma-4-E2B-it-qat-q4_0-gguf/resolve/675cff42a74c774d6cb76f76d8eacb49b48c9b93/gemma-4-E2B_q4_0-it.gguf \
  fa401b55b07ee70a54c6dae3903c783a6e65064312529ea57175cb5f8dec6634
