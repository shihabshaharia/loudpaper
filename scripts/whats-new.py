#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

"""What's new, from CHANGELOG.md to everywhere people look.

    python3 scripts/whats-new.py            puts it in README.md and scripts/release-notes.md
    python3 scripts/whats-new.py --check    says what's missing before a release, and stops it (scripts/release-mac.sh asks)

scripts/site-pages.py makes the website's /new page from the same file.
"""
import html, pathlib, re, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
START, END = "<!-- what's new: from CHANGELOG.md, by scripts/whats-new.py -->", "<!-- end of what's new -->"


def versions(text=None):
    """(name, date, the "elsewhere" note, its lines), newest first. "Next" has no date."""
    text = text or (ROOT / "CHANGELOG.md").read_text()
    found = []
    for part in re.split(r"^## ", text, flags=re.M)[1:]:
        head, body = part.split("\n", 1)
        name, date = re.fullmatch(r"(\S+)(?: \((.+)\))?", head.strip()).groups()
        note = re.search(r"<!-- elsewhere: (.*?) -->", body, re.S)
        lines = [line[2:].strip() for line in body.splitlines() if line.startswith("- ")]
        found.append((name, date, note and " ".join(note[1].split()), lines))
    return found


def out():
    return [v for v in versions() if v[0] != "Next"]


def marked(line):
    """One line as HTML: bold, code and links are all a line may have."""
    line = html.escape(line, quote=False)
    line = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", line)
    line = re.sub(r"`(.+?)`", r"<code>\1</code>", line)
    return re.sub(r"\[(.+?)\]\((https://[^)\"]+)\)", r'<a href="\2">\1</a>', line)


def readme(text):
    name, date, _, lines = out()[0]
    new = f"{START}\n**{name}**, {date}\n\n" + "\n".join("- " + line for line in lines) + f"\n{END}"
    if START not in text:
        sys.exit("README.md has no place for what's new")
    return re.sub(re.escape(START) + ".*?" + re.escape(END), lambda _: new, text, flags=re.S)


def notes(text):
    name, _, _, lines = out()[0]
    new = f"## New in {name}\n\n" + "\n".join("- " + line for line in lines) + "\n\n"
    text = re.sub(r"^## New in .*?(?=^## )", lambda _: new, text, count=1, flags=re.S | re.M)
    text = re.sub(r"^# Loudpaper \S+ beta", f"# Loudpaper {name} beta", text)
    return re.sub(r"Loudpaper-\d+\.\d+\.\d+\.dmg", f"Loudpaper-{name}.dmg", text)


def check():
    version = re.search(r'^version = "(.*)"', (ROOT / "Cargo.toml").read_text(), re.M)[1]
    wrong = []
    name, date, note, lines = out()[0]
    if name != version:
        wrong.append(f"CHANGELOG.md starts with {name}, but Cargo.toml says {version}: rename Next, with the date")
    if not date or not lines:
        wrong.append(f"CHANGELOG.md: {name} has no date or no lines")
    if not note or note.startswith("to do"):
        wrong.append(f"CHANGELOG.md: say what of {name} belongs on the landing page and in the README, and put it there")
    for file, made in [("README.md", readme), ("scripts/release-notes.md", notes)]:
        text = (ROOT / file).read_text()
        if made(text) != text:
            wrong.append(f"{file} is behind: run python3 scripts/whats-new.py")
    site = (ROOT / "site/index.html").read_text()
    if set(re.findall(r"Loudpaper-(\d+\.\d+\.\d+)\.dmg", site)) != {version} or f'"softwareVersion":"{version}"' not in site:
        wrong.append(f"site/index.html doesn't offer {version} everywhere")
    if "Copyright (c) 2026 Shihab Shaharia" not in (ROOT / "NOTICE").read_text():
        wrong.append("NOTICE has lost its copyright line")
    return wrong


if __name__ == "__main__":
    if sys.argv[1:] == ["--check"]:
        wrong = check()
        print("\n".join(wrong) if wrong else "what's new: ready")
        sys.exit(bool(wrong))
    for file, made in [("README.md", readme), ("scripts/release-notes.md", notes)]:
        path = ROOT / file
        path.write_text(made(path.read_text()))
