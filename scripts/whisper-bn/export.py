# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Turns a Hugging Face fine-tune of Whisper large-v3-turbo into the ONNX files sherpa-onnx reads, with sherpa-onnx's own
# export script. Run by export-whisper-bn.sh, which sets up its Python packages.
#     python export.py HF_FOLDER SHERPA_EXPORT_ONNX_PY
# Writes turbo-encoder.onnx, turbo-decoder.onnx, their int8 versions and turbo-tokens.txt into the current folder.
import importlib.util
import json
import os
import sys

import torch
import whisper
from safetensors.torch import load_file
from whisper.model import disable_sdpa

hf_folder, sherpa_script = sys.argv[1], sys.argv[2]

# Hugging Face names the weights differently from openai-whisper, which sherpa's script loads.
RENAMES = [
    ("model.", ""),
    (".layers.", ".blocks."),
    (".self_attn.k_proj", ".attn.key"),
    (".self_attn.q_proj", ".attn.query"),
    (".self_attn.v_proj", ".attn.value"),
    (".self_attn.out_proj", ".attn.out"),
    (".self_attn_layer_norm", ".attn_ln"),
    (".encoder_attn.k_proj", ".cross_attn.key"),
    (".encoder_attn.q_proj", ".cross_attn.query"),
    (".encoder_attn.v_proj", ".cross_attn.value"),
    (".encoder_attn.out_proj", ".cross_attn.out"),
    (".encoder_attn_layer_norm", ".cross_attn_ln"),
    (".final_layer_norm", ".mlp_ln"),
    (".fc1", ".mlp.0"),
    (".fc2", ".mlp.2"),
    ("encoder.layer_norm", "encoder.ln_post"),
    ("decoder.layer_norm", "decoder.ln"),
    ("encoder.embed_positions.weight", "encoder.positional_embedding"),
    ("decoder.embed_positions.weight", "decoder.positional_embedding"),
    ("decoder.embed_tokens", "decoder.token_embedding"),
]

cfg = json.load(open(f"{hf_folder}/config.json"))
state = {}
for key, value in load_file(f"{hf_folder}/model.safetensors").items():
    if key.startswith("proj_out"):
        continue  # the same weights as the token embedding
    for a, b in RENAMES:
        key = key.replace(a, b)
    state[key] = value.float()
dims = whisper.model.ModelDimensions(
    n_mels=cfg["num_mel_bins"],
    n_vocab=cfg["vocab_size"],
    n_audio_ctx=cfg["max_source_positions"],
    n_audio_state=cfg["d_model"],
    n_audio_head=cfg["encoder_attention_heads"],
    n_audio_layer=cfg["encoder_layers"],
    n_text_ctx=cfg["max_target_positions"],
    n_text_state=cfg["d_model"],
    n_text_head=cfg["decoder_attention_heads"],
    n_text_layer=cfg["decoder_layers"],
)
model = whisper.model.Whisper(dims)
model.load_state_dict(state)
# turbo's, for word timings; the fine-tune didn't change the layout
model.set_alignment_heads(whisper._ALIGNMENT_HEADS["large-v3-turbo"])

spec = importlib.util.spec_from_file_location("sherpa_export", sherpa_script)
export = importlib.util.module_from_spec(spec)
spec.loader.exec_module(export)
export.load_model = lambda name: model

# torch writes the big encoder as one file per weight, and sherpa then copies them into one: delete the loose ones
# straight away, or it needs 2.5 GB more disk
before = set(os.listdir("."))
add_meta_data = export.add_meta_data


def add_meta_data_and_tidy(filename, meta_data):
    add_meta_data(filename, meta_data)
    for name in set(os.listdir(".")) - before:
        if os.path.isfile(name) and not name.endswith((".onnx", ".weights", ".txt")):
            os.remove(name)


export.add_meta_data = add_meta_data_and_tidy
# the script was written for the older exporter
plain_export = torch.onnx.export
torch.onnx.export = lambda *a, **k: plain_export(*a, dynamo=False, **k)
sys.argv = [sys.argv[0], "--model", "turbo"]
torch.set_num_threads(6)
with torch.no_grad(), disable_sdpa():
    export.main()
