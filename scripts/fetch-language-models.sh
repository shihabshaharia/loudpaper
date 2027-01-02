#!/bin/sh
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Downloads the models the languages example compares for Bangla and Hindi, each into its own folder in models/
# (about 3 GB to download, more once unpacked). Pass a model's short name (tinyasr, indic, indic-bn, indic-hi, omni, omni-full, qwen,
# rumble, vosk, turbo, tiny, voxlingua, hinglish) to fetch just that one. omni-full, the unquantised Omnilingual model (1.3 GB), is only fetched when named.
# Mozilla AI's Bangla Whisper isn't published for sherpa-onnx: scripts/export-whisper-bn.sh makes it.
set -eu
cd "$(dirname "$0")/.."
mkdir -p models
base=https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models
hf=https://huggingface.co

# not on Windows, which has the other in Git's shell
command -v shasum >/dev/null || shasum() { shift 2; sha256sum "$@"; }

# fetch URL FILE SHA256 ("-" where the publisher gives no checksum; Whisper's are pinned to what was downloaded)
fetch() {
  [ -f "$2" ] || { curl -fL --progress-bar "$1" -o "$2.part" && mv "$2.part" "$2"; }
  if [ "$3" = "-" ]; then
    echo "no published checksum for ${2##*/}: $(shasum -a 256 "$2" | cut -d' ' -f1)"
  elif ! echo "$3  $2" | shasum -a 256 -c - >/dev/null; then
    echo "checksum mismatch: $2" >&2; exit 1
  fi
}
# release NAME SHA256: a sherpa-onnx release, unpacked into models/NAME
release() {
  [ -d "models/$1" ] && return
  fetch "$base/$1.tar.bz2" "models/$1.tar.bz2" "$2"
  tar xjf "models/$1.tar.bz2" -C models && rm "models/$1.tar.bz2"
}
want() { [ -z "${1:-}" ] || [ "$1" = "$2" ]; }
only="${1:-}"

# AI4Bharat's IndicConformer, converted by a third party (meetsync), pinned to one commit
if want "$only" indic; then
  dir=models/indic-conformer-meetsync
  mkdir -p $dir
  at=$hf/meetsync/indic-conformer-onnx-sherpa/resolve/e19ba0d2f49c243fe4ce79ae3334526a03e753ae
  fetch $at/model.int8.onnx $dir/model.int8.onnx b99a01834cd1a72cd9be682a0b9543df6b152ef7dfceba88d3dbf59fbb77075d
  fetch $at/tokens.txt $dir/tokens.txt 743aeb755c4489bc734a6705578552b072ffb45055aeeb5db19ae7761a424882
  fetch $at/LICENSE $dir/LICENSE -
fi

# AI4Bharat's one-language IndicConformers (MIT), exported to ONNX by OpenVoiceOS for onnx-asr. sherpa-onnx also needs
# a few facts about each written into the file, which takes uv.
openvoiceos() { # LANG COMMIT MODEL_SHA256 VOCAB_SHA256
  dir=models/indic-conformer-$1-openvoiceos
  [ -f $dir/tokens.txt ] && return
  mkdir -p $dir
  at=$hf/OpenVoiceOS/ai4bharat-indicconformer-$1-onnx/resolve/$2
  fetch $at/model.int8.onnx $dir/model.int8.onnx $3
  fetch $at/vocab.txt $dir/vocab.txt $4
  uv run -q --no-project --with onnx python -I -c '
import onnx, sys
m = onnx.load(sys.argv[1])
meta = {"vocab_size": sys.argv[2], "subsampling_factor": "4", "normalize_type": "per_feature", "model_type": "EncDecCTCModelBPE"}
for k, v in meta.items():
    p = m.metadata_props.add()
    p.key, p.value = k, v
onnx.save(m, sys.argv[1])
' $dir/model.int8.onnx "$(wc -l <$dir/vocab.txt | tr -d ' ')"
  mv $dir/vocab.txt $dir/tokens.txt
}
want "$only" indic-bn && openvoiceos bn 46053d8f1c1b1ed12eb1b34f3f7ccf8512fb08b1 \
  800f1dd216bc85ebd0ab9b18f35e83d34665b61f24db382683a68616922bf753 0d9b40979a36302b1e673fe45d90c81bc3f0a82882988b32ae004b866e30290a
want "$only" indic-hi && openvoiceos hi 8960b8611af5b8c375d442d52907360176410c8b \
  c2044177b6d44494fe40be755466845a4c7bd1b5a5d1f6a15b33b2b4ba6011cd 152e58dc9469feb8f74fb006245616ad7cd91b3f7a5ace72ec53f970db10c981

# TinyASR (Apache-2.0), by dkaraush and Telegram: what the app reads Bangla and Hindi with, and its silence filter
if want "$only" tinyasr; then
  dir=models/tinyasr
  mkdir -p $dir
  at=$hf/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models
  fetch $at/bn.tzf.gz $dir/bn.tzf.gz acf676cdf33b97072f83224a5af7af105f1a4d86d7e448b6a4afc5d387cba791
  fetch $at/hi-mr-ur.tzf.gz $dir/hi-mr-ur.tzf.gz e3e961db0dfb0fc7508b70015280a1e7aae97d5a458840ca08b7d475e59a94ed
  fetch $at/silero_vad.onnx.gz $dir/silero_vad.onnx.gz 4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13
fi

want "$only" omni && release sherpa-onnx-omnilingual-asr-1600-languages-300M-ctc-v2-int8-2026-02-05 \
  951b32409aade32bd525310bb39e9666773ba3fc611a39e817f620936d76c631
if [ "$only" = omni-full ]; then
  dir=models/sherpa-onnx-omnilingual-asr-1600-languages-300M-ctc-v2-2026-02-05
  mkdir -p $dir
  at=$hf/csukuangfj2/sherpa-onnx-omnilingual-asr-1600-languages-300M-ctc-v2-2026-02-05/resolve/18ae67358a39b25a7305322332750650b6407d3f
  fetch $at/model.onnx $dir/model.onnx 32432a0afa53180d08553de33baec1a36a43141bded193a26bcf2bed0bcd9c13
  fetch $at/tokens.txt $dir/tokens.txt 7d99997ef207ff14c2cfe825f2aa037528ea250113cc3c6392bfe49326884ba6
fi
want "$only" qwen && release sherpa-onnx-qwen3-asr-0.6B-int8-2026-03-25 \
  393f8a14e2f5fb96746aaab342997a40641001fbd5bf9592a080a8329178ee96
# Reson8's Rumble-2-Flash: Qwen3-ASR's design, trained for 45 languages including Bangla
want "$only" rumble && release sherpa-onnx-rumble-2-flash-int8-2026-12-04 \
  c79f486d5a042af4c1ab7b53e481422fa7692a02a5f3bc8985e2c984439d1c41
want "$only" vosk && release sherpa-onnx-streaming-zipformer-bn-vosk-2026-02-09 \
  1bc89d81ee33ba7ddef8454736aeeb55e3cc1593274272485c6da342202b4b18
want "$only" turbo && release sherpa-onnx-whisper-turbo \
  b11acbbcd660b44a8e0df33724feb5aaa709cf65668f2823d59f656312544f22
# VoxLingua107 (SpeechBrain's ECAPA, Apache-2.0) exported to ONNX by krut42: tells Bangla from Hindi
if want "$only" voxlingua; then
  dir=models/voxlingua107-ecapa-krut42
  mkdir -p $dir
  at=$hf/krut42/voice-lid-ecapa-voxlingua107/resolve/main
  fetch $at/lid-ecapa-voxlingua107.int8.onnx $dir/lid-ecapa-voxlingua107.int8.onnx \
    3f1504000353f1da5015ae0df0bdae8d1fd7064680e45a8c9cb02740d78c4fa9
  fetch $at/lid-labels.txt $dir/lid-labels.txt 8be3791b6a1dfe2db769f32e93d6e7571a42662f3336a33ad837409745d5af04
  fetch $at/LICENSE $dir/LICENSE c71d239df91726fc519c6eb72d318ec65820627232b2f796219e87dcf35d0ab4
fi
# Srota-Conv (Apache-2.0), a Hinglish fine-tune of Qwen3-ASR 0.6B, exported to sherpa-onnx int8 by scazzy: reads Hindi
# dictations with English in them a second time, for their English (952 MB)
if want "$only" hinglish; then
  dir=models/qwen3-asr-0.6b-hinglish-int8
  mkdir -p $dir/tokenizer
  at=$hf/scazzy/qwen3-asr-0.6b-hinglish-hiacc-v1-sherpa-onnx-int8/resolve/0b06309bc9fa7aa29ff0e45beae5f401bfef8ff0
  fetch $at/conv_frontend.onnx $dir/conv_frontend.onnx 4857c84b097cd37e180579c1fe75467e8a43d74ac8372b6ccc990f178fff0c41
  fetch $at/encoder.int8.onnx $dir/encoder.int8.onnx e96d02f4ad5c7a472bf29fd80894f96f96127361ca743b5b179dc7a5e1fded99
  fetch $at/encoder.int8.onnx.data $dir/encoder.int8.onnx.data \
    876328991d89be00379720b522521bbb99240c9a5b0bd42b429eaff718f1aeaa
  fetch $at/decoder.int8.onnx $dir/decoder.int8.onnx 7c2837203c68715e206ed6ba7eb3b37f12eb5f1c563b4e7d5f6496ed938b6734
  fetch $at/decoder.int8.onnx.data $dir/decoder.int8.onnx.data \
    f1a713bcaf255f7eebd7746b35f726639a2d44f83faf9e58b43d422053079b80
  fetch $at/LICENSE $dir/LICENSE cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30
  fetch $at/tokenizer/config.json $dir/tokenizer/config.json \
    bb87b35c4e6a819686a531c39afe7cbce3b96beca395c02493dd2638a3c9f6af
  fetch $at/tokenizer/merges.txt $dir/tokenizer/merges.txt \
    8831e4f1a044471340f7c0a83d7bd71306a5b867e95fd870f74d0c5308a904d5
  fetch $at/tokenizer/tokenizer.json $dir/tokenizer/tokenizer.json \
    bd2a97b55c8f7f9c328c73ee9b9178771037e9f566dfca8e238a063d41cbac92
  fetch $at/tokenizer/tokenizer_config.json $dir/tokenizer/tokenizer_config.json \
    7f335cbd3b6f1036808e23613c1c1919f8d5570c11cb55420e5094e036f45669
  fetch $at/tokenizer/vocab.json $dir/tokenizer/vocab.json \
    ca10d7e9fb3ed18575dd1e277a2579c16d108e32f27439684afa0e10b1440910
fi
# the small Whisper, for telling languages apart where VoxLingua isn't there
want "$only" tiny && release sherpa-onnx-whisper-tiny \
  c46116994e539aa165266d96b325252728429c12535eb9d8b6a2b10f129e66b1
exit 0
