#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

"""Keeps the credit and licence lines at the top of every code file (https://reuse.software).

    python3 scripts/credits.py            adds the lines where they're missing
    python3 scripts/credits.py --check    says what's missing, and fails if anything is
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OWNER = "2026 Shihab Shaharia"
# whose code some files are partly made from, by the licence those files name
OTHERS = {"licenses/yogurt-MIT.txt": "2026 Frigade", "licenses/hex-MIT.txt": "2026 Christopher Langton"}
MARKS = {".rs": "//", ".swift": "//", ".mjs": "//", ".py": "#", ".sh": "#", ".ps1": "#"}
# lines that have to stay as they are, by file
KEPT = {
    "NOTICE": ["Copyright (c) 2026 Shihab Shaharia", "Based on Loudpaper, copyright (c) 2026 Shihab Shaharia"],
    "LICENSE": ["GNU AFFERO GENERAL PUBLIC LICENSE"],
    "THIRD_PARTY_NOTICES.md": list(OTHERS),
    "AGENTS.md": ["AGPL-3.0-only, copyright (c) 2026 Shihab Shaharia"],
    "README.md": ["Shihab Shaharia"],
    "crates/app/src/preferences/pages.rs": ["© 2026 Shihab Shaharia"],
}


def lines(path, text):
    """The lines `path` starts with."""
    # only a file's opening comment says whose code it's made from; elsewhere a licence is only named
    top = "\n".join(text.splitlines()[:16])
    others = [who for licence, who in OTHERS.items() if licence in top] if path.suffix == ".rs" else []
    mark = MARKS[path.suffix]
    owners = "".join(f"{mark} SPDX-FileCopyrightText: {who}\n" for who in [OWNER, *others])
    return f"{owners}{mark} SPDX-License-Identifier: AGPL-3.0-only{' AND MIT' if others else ''}\n"


def main():
    check = "--check" in sys.argv
    names = subprocess.run(
        ["git", "ls-files", "-co", "--exclude-standard"], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout.splitlines()
    # other projects' code keeps its own notices
    names = [n for n in names if not n.startswith("vendor/")]
    wrong, files = [], [ROOT / n for n in names if Path(n).suffix in MARKS and (ROOT / n).is_file()]
    for path in files:
        text = path.read_text(encoding="utf-8")
        want = lines(path, text)
        if want in text[:900]:
            continue
        name = str(path.relative_to(ROOT))
        if check or "SPDX-License-Identifier" in text[:900]:
            wrong.append(f"{name}: its first lines should be\n{want}")
            continue
        first = re.match(r"#![^\[\n]*\n", text)
        at = first.end() if first else 0
        path.write_text(text[:at] + want + "\n" + text[at:], encoding="utf-8")
        print("added to", name)
    for name, kept in KEPT.items():
        text = (ROOT / name).read_text(encoding="utf-8") if (ROOT / name).is_file() else ""
        wrong += [f"{name}: “{line}” is gone" for line in kept if line not in text]
    if wrong:
        sys.exit("\n".join(wrong))
    print(f"credits: all there, in {len(files)} code files")


main()
