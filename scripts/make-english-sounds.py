# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

"""Writes crates/core/words/en-sounds.txt: how common English words are said, so that one the Hindi or Bangla model
wrote in its own letters (मीटिंग, মিটিং) can be found again ("meeting"). crates/core/src/spelled_english.rs turns
these into the ways Hindi and Bangla spell them.

Each line is a word, its Zipf value from en.txt, and its pronunciation in CMUdict's ARPAbet (a word said two ways has
two lines). Only words of three letters or more, at least as common as LEAST_ZIPF: rarer English words find too many
Hindi and Bangla words that sound like them.

The pronunciations are CMUdict's (https://github.com/cmusphinx/cmudict), BSD-2-Clause, Carnegie Mellon University.

    python3 scripts/make-english-sounds.py        (fetches CMUdict into data-src/ the first time)
"""

import re
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORDS = ROOT / "crates" / "core" / "words"
DICT = ROOT / "data-src" / "cmudict" / "cmudict.dict"
URL = "https://raw.githubusercontent.com/cmusphinx/cmudict/master/cmudict.dict"
LEAST_ZIPF = 3.3

if not DICT.exists():
    DICT.parent.mkdir(parents=True, exist_ok=True)
    urllib.request.urlretrieve(URL, DICT)
zipf = dict(line.split("\t") for line in (WORDS / "en.txt").read_text(encoding="utf-8").splitlines())
lines = []
for line in DICT.read_text(encoding="utf-8").splitlines():
    word, *phones = line.split("#")[0].split()
    word = re.sub(r"\(\d+\)$", "", word)
    if word.isalpha() and len(word) >= 3 and float(zipf.get(word, 0)) >= LEAST_ZIPF:
        lines.append(f"{word}\t{zipf[word]}\t{' '.join(phones)}")
(WORDS / "en-sounds.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
print(len(lines), "pronunciations")
