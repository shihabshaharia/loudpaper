#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

"""Keeps the credit and licence lines at the top of every file that can have them (https://reuse.software). Pictures,
sounds, fonts and word lists can't: REUSE.toml says whose those are.

    python3 scripts/credits.py            adds the lines where they're missing
    python3 scripts/credits.py --check    says what's missing, and fails if anything is
"""
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OWNER = "2026 Shihab Shaharia"
# whose code some files are partly made from, by the licence those files name
OTHERS = {"licenses/yogurt-MIT.txt": "2026 Frigade", "licenses/hex-MIT.txt": "2026 Christopher Langton"}
MARKS = {".rs": "//", ".swift": "//", ".mjs": "//", ".py": "#", ".sh": "#", ".ps1": "#", ".toml": "#", ".yml": "#"}
MARKS |= {".cff": "#", ".gitignore": "#", ".html": "<!--", ".svg": "<!--", ".md": "<!--"}
# Windows' own
MARKS |= {".gitattributes": "#", ".rc": "//", ".iss": ";", ".xml": "<!--"}
# files of other kinds that take a # line
NAMED = {"scripts/hooks/pre-commit": "#", "site/robots.txt": "#", "crates/core/data/hints.txt": "#", "crates/core/data/vocabulary.txt": "#"}
# lines that have to stay as they are, by file
KEPT = {
    "NOTICE": ["Copyright (c) 2026 Shihab Shaharia", "Based on Loudpaper, copyright (c) 2026 Shihab Shaharia"],
    "LICENSE": ["GNU AFFERO GENERAL PUBLIC LICENSE"],
    "THIRD_PARTY_NOTICES.md": list(OTHERS),
    "AGENTS.md": ["AGPL-3.0-only, copyright (c) 2026 Shihab Shaharia"],
    "README.md": ["Shihab Shaharia"],
    "crates/app/src/preferences/pages.rs": ["© 2026 Shihab Shaharia"],
    "site/index.html": ["© 2026 Shihab Shaharia"],
    "CITATION.cff": ["family-names: Shaharia"],
    # these tools read their own file, which brings in AGENTS.md
    "CLAUDE.md": ["@AGENTS.md"],
    "GEMINI.md": ["@AGENTS.md"],
}


def marking(name):
    """How a comment starts in the file `name`, if it can have one."""
    path = Path(name)
    return NAMED.get(name) or MARKS.get(path.suffix or path.name)


def elsewhere():
    """What REUSE.toml speaks for: whether it does for a file, by its name."""
    told = tomllib.loads((ROOT / "REUSE.toml").read_text(encoding="utf-8"))["annotations"]
    paths = [p for each in told for p in ([each["path"]] if isinstance(each["path"], str) else each["path"])]
    # ** goes into folders, * doesn't
    ways = [re.escape(p).replace(r"\*\*", ".*").replace(r"\*", "[^/]*") for p in paths]
    return lambda name: any(re.fullmatch(way, name) for way in ways)


def lines(name, text):
    """The credit lines the file `name` should have."""
    # only a file's opening comment says whose code it's made from; elsewhere a licence is only named
    top = "\n".join(text.splitlines()[:16])
    others = [who for licence, who in OTHERS.items() if licence in top] if name.endswith(".rs") else []
    mark = marking(name)
    said = [f"SPDX-FileCopyrightText: {who}" for who in [OWNER, *others]]
    said.append(f"SPDX-License-Identifier: AGPL-3.0-only{' AND MIT' if others else ''}")
    if mark == "<!--":
        return f"<!-- {said[0]} -->\n<!-- {said[1]} -->\n"
    return "".join(f"{mark} {line}\n" for line in said)


def place(name, text):
    """Where in `text` they go: after what has to come first."""
    # a picture's own element, so that the file still starts as one
    first = re.match(r"<svg[^>]*>" if name.endswith(".svg") else r"#![^\[\n]*\n|<!doctype html>\n|<\?xml[^>]*>\r?\n", text, re.I)
    return first.end() if first else 0


def main():
    check = "--check" in sys.argv
    names = subprocess.run(
        ["git", "ls-files", "-co", "--exclude-standard"], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout.splitlines()
    # other projects' code in vendor/ keeps its own notices
    names = [n for n in names if (ROOT / n).is_file() and not n.startswith("vendor/")]
    spoken_for = elsewhere()
    wrong, files = [], [n for n in names if marking(n) and not spoken_for(n)]
    for name in files:
        path = ROOT / name
        text = path.read_text(encoding="utf-8")
        want = lines(name, text)
        if want in text[:900]:
            continue
        if check or "SPDX-License-Identifier" in text[:900]:
            wrong.append(f"{name}: its first lines should be\n{want}")
            continue
        at = place(name, text)
        gap = "" if name.endswith((".svg", ".html", ".txt", ".xml")) else "\n"
        path.write_text(text[:at] + want + gap + text[at:], encoding="utf-8")
        print("added to", name)
    told = {"LICENSE", "NOTICE", "REUSE.toml"}
    wrong += [
        f"{name}: say whose it is in REUSE.toml, as it can't have the lines itself"
        for name in names
        if not marking(name) and name not in told and not name.endswith(".LICENSE") and not spoken_for(name)
    ]
    for name, kept in KEPT.items():
        text = (ROOT / name).read_text(encoding="utf-8") if (ROOT / name).is_file() else ""
        wrong += [f"{name}: “{line}” is gone" for line in kept if line not in text]
    if wrong:
        sys.exit("\n".join(wrong))
    print(f"credits: all there, in {len(files)} files, and REUSE.toml speaks for the other {len(names) - len(files)}")


main()
