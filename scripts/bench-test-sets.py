# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy<3", "soundfile==0.13.1", "pyarrow==21.0.0"]
# ///
"""Sends clips from the public test sets in datasets/ (scripts/fetch-test-sets.sh) through Loudpaper's own speech helper,
with English, Bangla and Hindi chosen, exactly as a dictation is read, and reports:
- how often the language was told right, overall and by how long the clip is, with what it was taken for;
- how many words (WER) and letters (CER) came out wrong against the set's own text, for clips read in the right one.

    uv run scripts/bench-test-sets.py target/release/loudpaper [SET ...] [--each N] [--seed S] [--out FILE.tsv]

Sets: fleurs-en, fleurs-bn, fleurs-hi, subakko, mucs-bn-en, mucs-hi-en, commands. N clips are drawn at random from each
(default 150), the same ones for the same seed, so two versions of the app can be compared.
"""

import argparse, csv, io, os, random, re, struct, subprocess, sys, tempfile, time, unicodedata
from pathlib import Path

import numpy as np
import soundfile as sf

ROOT = Path(__file__).resolve().parent.parent
DATA = ROOT / "datasets"
RATE = 16_000
NAMES = {0: "en", 1: "bn", 2: "hi"}
ALL = 0b111  # English, Bangla and Hindi chosen


def resampled(samples, rate):
    if samples.ndim > 1:
        samples = samples.mean(axis=1)
    if rate != RATE:
        at = np.arange(0, len(samples) * RATE / rate) * rate / RATE
        samples = np.interp(at, np.arange(len(samples)), samples)
    return samples.astype(np.float32)


# Each loader gives (clip id, expected language, reference text or None, a function that returns the samples).


def fleurs(code):
    folder = DATA / f"fleurs-{code}"
    rows = list(csv.reader(open(folder / "test.tsv", encoding="utf-8"), delimiter="\t", quoting=csv.QUOTE_NONE))
    wavs = {p.name: p for p in folder.rglob("*.wav")}
    for row in rows:
        if row[1] in wavs:
            path = wavs[row[1]]
            yield row[1], code, row[2], lambda path=path: resampled(*sf.read(path, dtype="float32"))


def subakko():
    import pyarrow.parquet as pq

    table = pq.read_table(DATA / "subakko" / "test-0.parquet")
    for n, (audio, text) in enumerate(zip(table.column("audio").to_pylist(), table.column("transcription").to_pylist())):
        yield f"subakko-{n}", "bn", text, lambda audio=audio: resampled(*sf.read(io.BytesIO(audio["bytes"]), dtype="float32"))


def kaldi(folder):
    """A Kaldi-style test folder: wav.scp, segments (optional) and text."""
    root = next(p.parent for p in sorted(folder.rglob("text")))
    text = dict(line.rstrip("\n").split(maxsplit=1) for line in open(root / "text", encoding="utf-8") if " " in line)
    wavs = {}
    for line in open(root / "wav.scp", encoding="utf-8"):
        key, path = line.split(maxsplit=1)
        path = path.strip()
        found = next(folder.rglob(Path(path).name), None)
        wavs[key] = found
    segments = root / "segments"
    if segments.exists():
        for line in open(segments, encoding="utf-8"):
            seg, key, start, end = line.split()
            if seg in text and wavs.get(key):
                yield seg, text[seg], wavs[key], float(start), float(end)
    else:
        for key, path in wavs.items():
            if key in text and path:
                yield key, text[key], path, None, None


_whole = {}


def cut(path, start, end):
    if path not in _whole:
        _whole.clear()
        _whole[path] = resampled(*sf.read(path, dtype="float32"))
    samples = _whole[path]
    return samples if start is None else samples[int(start * RATE) : int(end * RATE)]


def mucs(code):
    for seg, text, path, start, end in kaldi(DATA / f"mucs-{code}-en"):
        yield seg, code, text, lambda p=path, s=start, e=end: cut(p, s, e)


def commands():
    for path in sorted((DATA / "commands").rglob("*.wav")):
        if "_background_noise_" not in path.parts and "_silence_" not in path.parts:
            yield f"{path.parent.name}/{path.name}", "en", path.parent.name, lambda path=path: resampled(*sf.read(path, dtype="float32"))


SETS = {
    "fleurs-en": lambda: fleurs("en"),
    "fleurs-bn": lambda: fleurs("bn"),
    "fleurs-hi": lambda: fleurs("hi"),
    "subakko": subakko,
    "mucs-bn-en": lambda: mucs("bn"),
    "mucs-hi-en": lambda: mucs("hi"),
    "commands": commands,
}


def words(text):
    text = unicodedata.normalize("NFC", text.lower().replace("য়", "য়"))
    return [w for w in re.split(r"[^\wঀ-৿ऀ-ॿ']+", text) if w]


def edits(a, b):
    d = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        p, d[0] = d[0], i
        for j, y in enumerate(b, 1):
            p, d[j] = d[j], min(d[j] + 1, d[j - 1] + 1, p + (x != y))
    return d[-1]


class Helper:
    def __init__(self, binary):
        self.proc = subprocess.Popen([binary, "--reader"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)

    def read(self, samples):
        n = len(samples)
        self.proc.stdin.write(bytes([0x80 | ALL, 0]) + struct.pack("<I", 0) + struct.pack("<I", n) + samples.astype("<f4").tobytes())
        self.proc.stdin.flush()
        how, language = self.proc.stdout.read(2)
        length = struct.unpack("<I", self.proc.stdout.read(4))[0]
        return NAMES[language], self.proc.stdout.read(length).decode()


def bucket(seconds):
    return "under 2 s" if seconds < 2 else "2–5 s" if seconds < 5 else "5–15 s" if seconds < 15 else "15 s and more"


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("binary")
    ask.add_argument("sets", nargs="*", default=[s for s in SETS])
    ask.add_argument("--each", type=int, default=150)
    ask.add_argument("--seed", type=int, default=7)
    ask.add_argument("--out")
    args = ask.parse_args()
    settings = Path(tempfile.mkdtemp()) / "settings.txt"
    settings.write_text("setup = done\nlanguage = english, bangla, hindi\n")
    os.environ["LOUDPAPER_SETTINGS"] = str(settings)
    helper = Helper(args.binary)
    out = csv.writer(open(args.out, "w", newline="", encoding="utf-8"), delimiter="\t") if args.out else None
    if out:
        out.writerow(["set", "clip", "seconds", "said", "heard", "wrong_words", "words", "wrong_letters", "letters", "reference", "text"])
    for name in args.sets:
        if not (DATA / name.replace("subakko", "subakko")).exists():
            print(f"{name}: not downloaded (scripts/fetch-test-sets.sh {name})")
            continue
        clips = list(SETS[name]())
        random.Random(args.seed).shuffle(clips)
        clips = clips[: args.each]
        right, by_length, mixups, werr, wn, cerr, cn, spent, total = 0, {}, {}, 0, 0, 0, 0, 0.0, 0.0
        for clip, said, reference, load in clips:
            samples = load()
            seconds = len(samples) / RATE
            started = time.time()
            heard, text = helper.read(samples)
            spent += time.time() - started
            total += seconds
            ok = heard == said
            right += ok
            b = by_length.setdefault(bucket(seconds), [0, 0])
            b[0] += ok
            b[1] += 1
            if not ok:
                mixups[f"{said}→{heard}"] = mixups.get(f"{said}→{heard}", 0) + 1
            row = [name, clip, f"{seconds:.1f}", said, heard, "", "", "", "", reference or "", text]
            if reference is not None and ok and name != "commands":
                r, h = words(reference), words(text)
                we, ce = edits(r, h), edits("".join(r), "".join(h))
                werr, wn, cerr, cn = werr + we, wn + len(r), cerr + ce, cn + len("".join(r))
                row[5:9] = [we, len(r), ce, len("".join(r))]
            if out:
                out.writerow(row)
        n = len(clips)
        lengths = ", ".join(f"{k} {v[0]}/{v[1]}" for k, v in sorted(by_length.items(), key=lambda kv: list(map(bucket, [1, 3, 10, 20])).index(kv[0])))
        print(f"{name}: language right {right}/{n} ({100 * right / max(n, 1):.0f}%); {lengths}; mix-ups {mixups or 'none'}")
        if wn:
            print(f"  read in the right language: {100 * werr / wn:.0f}% of words wrong, {100 * cerr / cn:.0f}% of letters")
        print(f"  {total / 60:.1f} min of speech read in {spent / 60:.1f} min", flush=True)


if __name__ == "__main__":
    main()
