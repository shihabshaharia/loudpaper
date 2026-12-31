# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# /// script
# requires-python = ">=3.11"
# dependencies = ["onnxruntime==1.23.2", "numpy<3"]
# ///
"""How often VoxLingua107 (SpeechBrain's ECAPA, int8 ONNX) names the language of each recording.

    uv run scripts/detect-voxlingua.py recordings

Recordings are 16 kHz mono WAV files in one folder per language, named by its code: recordings/en, recordings/bn,
recordings/hi. For each choice of languages, it counts how often the likeliest of them is the right one, for all
recordings and for those of 2 s and more. `--each` prints every recording's top guesses.
"""

import sys
import time
import wave
from itertools import combinations
from pathlib import Path

import numpy as np
import onnxruntime as ort

MODEL = Path(__file__).resolve().parent.parent / "models/voxlingua107-ecapa-krut42"
RATE = 16_000
LANGUAGES = ("en", "bn", "hi")


def read(path):
    with wave.open(str(path)) as w:
        assert w.getframerate() == RATE and w.getnchannels() == 1 and w.getsampwidth() == 2, path
        return np.frombuffer(w.readframes(w.getnframes()), dtype="<i2").astype(np.float32) / 32768


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    each = "--each" in sys.argv
    root = Path(args[0] if args else "recordings")
    labels = (MODEL / "lid-labels.txt").read_text().split()
    options = ort.SessionOptions()
    options.intra_op_num_threads = 4
    session = ort.InferenceSession(str(MODEL / "lid-ecapa-voxlingua107.int8.onnx"), options)
    takes = []  # (said, seconds, {code: chance})
    slowest = 0.0
    # other folders (mixed, other) aren't one language
    for folder in sorted(p for p in root.iterdir() if p.is_dir() and p.name in LANGUAGES):
        for path in sorted(folder.glob("*.wav")):
            samples = read(path)
            if len(samples) < RATE // 2:
                continue
            at = time.perf_counter()
            # the first 10 s say as much as the whole, per the model card
            logp = session.run(None, {"wav": samples[None, : 10 * RATE]})[0][0]
            slowest = max(slowest, time.perf_counter() - at)
            chances = dict(zip(labels, np.exp(logp).tolist()))
            takes.append((folder.name, len(samples) / RATE, chances))
            if each:
                top = sorted(chances.items(), key=lambda kv: -kv[1])[:3]
                print(f"{folder.name}/{path.name:<22} {len(samples) / RATE:5.1f} s  " + ", ".join(f"{c} {p:.2f}" for c, p in top))
    spoken = sorted({said for said, _, _ in takes})
    print(f"VoxLingua107 ECAPA int8, {len(takes)} recordings; slowest {slowest:.2f} s")
    for n in range(len(spoken), 1, -1):
        for chosen in combinations(spoken, n):
            for label, least in (("all", 0), ("2 s and more", 2)):
                mine = [(said, ch) for said, secs, ch in takes if said in chosen and secs >= least]
                right = sum(max(chosen, key=lambda c: ch.get(c, 0)) == said for said, ch in mine)
                wrong = {}
                for said, ch in mine:
                    pick = max(chosen, key=lambda c: ch.get(c, 0))
                    if pick != said:
                        wrong[f"{said}→{pick}"] = wrong.get(f"{said}→{pick}", 0) + 1
                misses = ", ".join(f"{k} {v}" for k, v in sorted(wrong.items()))
                print(f"  among {'+'.join(chosen):<9} {label:<13} {right:3} of {len(mine):3}  {misses}")


if __name__ == "__main__":
    main()
