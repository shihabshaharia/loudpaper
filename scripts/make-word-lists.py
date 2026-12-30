# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# /// script
# requires-python = ">=3.11"
# dependencies = ["wordfreq==3.1.1"]
# ///
"""Writes crates/core/words/{en,bn,hi}.txt: each language's most common words, one a line with how common it is (its
Zipf value, the log of how often it appears per billion words; 7 is "the", 3 is a word seen once per million). Short
dictations are told apart by how common the words each language's model wrote are.

The lists come from wordfreq (https://github.com/rspeer/wordfreq) by Robyn Speer, whose data is CC BY-SA 4.0.

    uv run scripts/make-word-lists.py
"""

from pathlib import Path

from wordfreq import top_n_list, zipf_frequency

OUT = Path(__file__).resolve().parent.parent / "crates" / "core" / "words"
EACH = 30_000
# Bangla's and Hindi's models write only their own letters, so only words in them count
SCRIPT = {"bn": ("\u0980", "\u09ff"), "hi": ("\u0900", "\u097f")}

for language in ("en", "bn", "hi"):
    lines = []
    for word in top_n_list(language, EACH):
        if any(c.isspace() for c in word):
            continue
        if language in SCRIPT and not any(SCRIPT[language][0] <= c <= SCRIPT[language][1] for c in word):
            continue
        lines.append(f"{word}\t{zipf_frequency(word, language):.2f}")
    (OUT / f"{language}.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(language, len(lines), "words, least common", lines[-1])
