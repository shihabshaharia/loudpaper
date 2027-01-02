#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

"""Writes licenses/THIRD-PARTY-CRATES.md: the licence text of every Rust crate the shipped app links.

Run it from anywhere, with:  python3 -I scripts/crate-licenses.py

It asks `cargo metadata --locked` (so it follows Cargo.lock and needs no network once the crates are downloaded) for the
dependency graph of the shipped packages (`voice-app`, and `voice-mcp`, whose loudpaper-mcp ships inside the app) on
macOS, aarch64 and x86_64. It walks the normal dependencies only: dev
dependencies and build dependencies (and whatever only they pull in) are left out. Proc-macro crates are normal
dependencies to Cargo, so they are included even though they do not end up in the binary; that errs on the side of
too many notices.

For each third-party crate it reads the SPDX `license` expression and the licence files in the crate's source folder
(LICENSE*, LICENCE*, COPYING*, NOTICE*, and `license_file`). It only reads ~/.cargo/registry and ~/.cargo/git, and runs
cargo with --offline.

Some crates name their licence in Cargo.toml but ship no licence file (the objc2 family, for one). For those it uses,
in this order: the licence files of another crate in the list from the same project (same repository) that has the
same licence expression; otherwise the standard text of each licence the expression names, taken from the other
crates' own files (the most common unfilled MIT, Apache-2.0 and Zlib texts). Each such crate gets its copyright
holders: the authors in its Cargo.toml, the copyright lines at the top of its source files, or failing both, the
authors of the other crates from the same project. Source headers that point to a licence file the crate does not ship
(accesskit's LICENSE.chromium) are filled in from a known text where there is one, and listed in "About some of these texts".

Exit status is non-zero if Cargo.lock has a crate the script could not account for, that is: a crate Cargo.lock lists
that `cargo metadata` does not, or one the app links whose source folder is missing, that states no licence at all,
or that ships no licence file and names a licence there is no standard text for. Licences that may not be compatible
with AGPL-3.0-only, texts filled in from elsewhere, and crates with no copyright holder named go to the "About some of these texts"
section at the top of the output and to stderr, but do not change the exit status.

Options (for testing): --root DIR   the workspace to read (default: the folder above scripts/)
                       --output FILE  where to write (default: ROOT/licenses/THIRD-PARTY-CRATES.md)
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tomllib
from collections import defaultdict
from pathlib import Path

# The workspace packages whose binaries ship in the app: voice-app (Loudpaper) and voice-mcp (loudpaper-mcp).
APP_PACKAGES = ["voice-app", "voice-mcp"]
# The workspace's own crates, which are not third party.
WORKSPACE_CRATES = {"voice-app", "voice-core", "voice-mcp", "voice-speech", "voice-notes"}
# Other people's crates kept in this repo, changed a little: third party all the same.
VENDORED_CRATES = {"tinyasr": "in this repo, in vendor/tinyasr, from https://github.com/dkaraush/tinyasr",
                   "transcribe-cpp-sys": "in this repo, in vendor/transcribe-cpp-sys, from "
                                         "https://github.com/handy-computer/transcribe.cpp"}
PLATFORMS = ["aarch64-apple-darwin", "x86_64-apple-darwin"]

# Clearly fine to distribute inside an AGPL-3.0-only app. Compared case-insensitively.
ALLOWED = {
    "bzip2-1.0.6",
    "mit", "apache-2.0", "bsd-2-clause", "bsd-3-clause", "isc", "zlib", "unicode-3.0", "unicode-dfs-2016",
    "cc0-1.0", "mpl-2.0", "bsl-1.0", "0bsd",
}
LICENCE_FILE = re.compile(r"^(licen[sc]e|copying|notice)", re.IGNORECASE)

# Licence files that source headers point to but the crate does not ship: (description, our copy, its origin).
KNOWN_NOTICES = {
    "LICENSE.chromium": ("the Chromium licence (BSD-3-Clause)", "licenses/accesskit-chromium-BSD.txt",
                         "https://github.com/AccessKit/accesskit/blob/main/LICENSE.chromium"),
}


def main():
    here = Path(__file__).resolve().parent
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--root", type=Path, default=here.parent)
    ap.add_argument("--output", type=Path)
    args = ap.parse_args()
    root = args.root.resolve()
    output = args.output or root / "licenses" / "THIRD-PARTY-CRATES.md"

    # The graph for macOS only (this also drops the other platforms' crates from "packages"), and the whole of
    # Cargo.lock, to check that every crate is accounted for.
    meta = cargo_metadata(root, PLATFORMS)
    pkgs = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    every = {(p["name"], p["version"]) for p in cargo_metadata(root, [])["packages"]}

    problems = []  # make the exit status non-zero

    # Every crate in Cargo.lock must be one cargo metadata knows, and the other way round.
    with open(root / "Cargo.lock", "rb") as f:
        lock = tomllib.load(f)
    lock_keys = {(p["name"], p["version"]) for p in lock["package"]}
    meta_keys = every
    for name, version in sorted(lock_keys - meta_keys):
        problems.append(f"{name} {version} is in Cargo.lock but not in cargo metadata")
    for name, version in sorted(meta_keys - lock_keys):
        problems.append(f"{name} {version} is in cargo metadata but not in Cargo.lock")
    members = {p["name"] for p in pkgs.values() if p["source"] is None}
    known = WORKSPACE_CRATES | set(VENDORED_CRATES)
    if members != known:
        problems.append(f"the workspace crates are {sorted(members)}, not {sorted(known)}")

    # The normal dependencies of the shipped packages.
    linked = set()
    for name in APP_PACKAGES:
        app = [i for i, p in pkgs.items() if p["name"] == name and p["source"] is None]
        if len(app) != 1:
            sys.exit(f"error: expected one {name} package, found {len(app)}")
        linked |= reachable(nodes, app[0])
    for i, p in pkgs.items():
        if p["source"] is None and p["name"] not in APP_PACKAGES and p["name"] in WORKSPACE_CRATES:
            extra = reachable(nodes, i) - linked
            extra = {j for j in extra if pkgs[j]["source"] is not None}
            if extra:
                print(f"note: {p['name']} is not (yet) a dependency of {' or '.join(APP_PACKAGES)}, and it would add "
                      f"{len(extra)} crate(s): {', '.join(sorted(pkgs[j]['name'] for j in extra))}", file=sys.stderr)
    third_party = sorted((pkgs[i] for i in linked if pkgs[i]["name"] not in WORKSPACE_CRATES),
                         key=lambda p: (p["name"], p["version"]))
    excluded = len(every) - len(WORKSPACE_CRATES) - len(third_party)

    # Read each crate's licence information.
    crates = []
    for p in third_party:
        src_dir = Path(p["manifest_path"]).parent
        label = f"{p['name']} {p['version']}"
        if not src_dir.is_dir():
            problems.append(f"{label}: source folder {src_dir} does not exist")
            continue
        expr = normalise_expr(p.get("license"))
        files = find_licence_files(src_dir, p.get("license_file"), p["source"] or "")
        if not expr and not files:
            problems.append(f"{label}: no licence expression and no licence file")
        crates.append({"name": p["name"], "version": p["version"], "expr": expr, "source": VENDORED_CRATES.get(p["name"]) or describe_source(p["source"]),
                       "files": files, "own_files": bool(files), "authors": authors(p), "project": project(p),
                       "dir": src_dir, "filled": [], "notes": []})
        c = crates[-1]
        c["headers"], c["refs"] = source_headers(src_dir)

    # Crates that ship no licence file: borrow from the same project, or use the standard texts.
    standard = standard_texts(crates)
    notices = known_notices(root)
    no_text = []  # (crate, licence id) with no text to use: an error
    for c in crates:
        if c["own_files"]:
            continue
        sibling = next((s for s in crates if s["own_files"] and s["project"] and s["project"] == c["project"]
                        and s["expr"] == c["expr"]), None)
        if sibling:
            for fname, text in sibling["files"]:
                c["files"].append((f"{fname} of {sibling['name']} {sibling['version']} (this package has none)", text))
            c["borrowed"] = sibling
            c["filled"].append(f"the licence files of {sibling['name']} {sibling['version']}, from the same project")
        else:
            for ident in licence_ids(c["expr"]):
                if ident in standard:
                    c["files"].append((f"standard {ident} text (this package has none)", standard[ident][0]))
                else:
                    no_text.append((c, ident))
            c["filled"].append("the standard text of each licence it names")
    for c in crates:
        # Licence files the source headers point to that the package does not ship.
        for fname in c["refs"]:
            if (c["dir"] / fname).exists() or re.fullmatch(r"LICEN[SC]E[-_.]?(MIT|APACHE|ZLIB)?(\.txt|\.md)?", fname,
                                                         re.IGNORECASE):
                continue
            if fname in notices:
                desc, text, origin = notices[fname]
                c["files"].append((f"{fname} (this package does not ship it; see About some of these texts)", text))
                c["notes"].append(f"its source files point to {fname}, which the package does not ship; {desc} is "
                                  f"given from {origin}")
            else:
                c["notes"].append(f"its source files point to {fname}, which the package does not ship, and no text "
                                  "for it was found")
    for c in crates:
        if not c["own_files"]:
            c["holders"] = holders(c, crates)
    for c, ident in no_text:
        problems.append(f"{c['name']} {c['version']}: ships no licence file and there is no standard {ident} text")

    if problems:
        print("error: Cargo.lock has crates this script could not account for:", file=sys.stderr)
        for line in problems[:30]:
            print("  " + line, file=sys.stderr)
        if len(problems) > 30:
            print(f"  ... and {len(problems) - 30} more", file=sys.stderr)
        sys.exit(1)

    # Deduplicate texts.
    uses = defaultdict(list)  # text -> [(crate, filename)]
    for c in crates:
        for fname, text in c["files"]:
            uses[text].append((c, fname))
    shared = [t for t, u in uses.items() if len(u) > 1]
    shared.sort(key=lambda t: (-len(uses[t]), t))
    shared_id = {t: i + 1 for i, t in enumerate(shared)}

    # About some of these texts.
    incompatible = []
    for c in crates:
        if not c["expr"]:
            incompatible.append((c, "no SPDX licence expression, only a licence file"))
            continue
        try:
            ok, bad = evaluate(c["expr"])
        except ValueError as e:
            incompatible.append((c, f"could not read the licence expression ({e})"))
            continue
        if not ok:
            incompatible.append((c, "not on the list of clearly compatible licences: " + ", ".join(sorted(set(bad)))))
    no_file = [c for c in crates if not c["own_files"]]
    noted = [c for c in crates if c["notes"]]
    no_holder = [c for c in no_file if not c["holders"]]

    counts = defaultdict(int)
    for c in crates:
        counts[c["expr"] or "(none)"] += 1

    lock_hash = hashlib.sha256((root / "Cargo.lock").read_bytes()).hexdigest()
    out = []
    w = out.append
    w("# Third-party Rust crates\n")
    w("Loudpaper is licensed under the GNU AGPL v3 (see [LICENSE](../LICENSE)). It links the Rust crates below, each under its "
      "own licence, whose text follows. Generated by `scripts/crate-licenses.py` from `Cargo.lock` "
      f"(sha256 `{lock_hash[:16]}`); do not edit by hand.\n")
    w("The list is the normal dependencies of the " + " and ".join(f"`{n}`" for n in APP_PACKAGES) + " packages, "
      "whose programs ship in the app, on macOS (aarch64 and x86_64). Dev and "
      f"build dependencies are left out; proc-macro crates are included. {len(crates)} crates; {excluded} other "
      "crates in `Cargo.lock` are only used for other platforms, for tests or at build time. "
      "Texts are copied from each crate's own files. Texts that several crates share are given once, in "
      f"[Shared texts](#shared-texts). {len(no_file)} crates ship no licence file; their texts are filled in as "
      "[Crates that ship no licence file](#crates-that-ship-no-licence-file) says.\n")

    w("## About some of these texts\n")
    if not incompatible and not noted and not no_holder:
        w("Nothing.\n")
    if incompatible:
        w("### Licences that may not be compatible with AGPL-3.0-only\n")
        for c, why in incompatible:
            w(f"- {c['name']} {c['version']}: `{c['expr'] or '(none)'}`. {why}.")
        w("")
    if noted:
        w("### Texts filled in from elsewhere\n")
        for c in noted:
            for note in c["notes"]:
                w(f"- {c['name']} {c['version']}: {note}.")
        w("")
    if no_holder:
        w("### No copyright holder named\n")
        w("These ship no licence file, and neither the package nor another crate from its project names anyone.\n")
        for c in no_holder:
            w(f"- {c['name']} {c['version']}: `{c['expr']}`")
        w("")

    w("## Crates that ship no licence file\n")
    if not no_file:
        w("None.\n")
    else:
        w("These name their licence in `Cargo.toml` but the package has no licence file. Where another crate in this "
          "list comes from the same project under the same licence, its licence files are used. Otherwise the "
          "standard text of each licence named is given, with the crate's copyright holders: the authors in its "
          "`Cargo.toml`, the copyright lines at the top of its source files, or failing both the authors of the "
          "other crates from its project. Under an `OR` expression any one of the licences may be chosen; all are "
          "given. The standard texts are the most common unfilled ones among the other crates' own files:\n")
        for ident, (_, origin) in sorted(standard.items()):
            w(f"- {ident}: as in {origin}")
        w("")
        for c in no_file:
            w(f"- {c['name']} {c['version']} (`{c['expr']}`): {'; '.join(c['filled'])}. "
              f"Copyright holders: {describe_holders(c['holders'])}.")
        w("")

    w("## Summary\n")
    w("| Licence | Crates |")
    w("| --- | ---: |")
    for expr, n in sorted(counts.items(), key=lambda kv: (-kv[1], kv[0])):
        w(f"| {expr.replace('|', '/')} | {n} |")
    w(f"| **Total** | **{len(crates)}** |\n")

    w("## Crates\n")
    for c in crates:
        w(f"### {c['name']} {c['version']}\n")
        w(f"- Licence: `{c['expr'] or '(none stated)'}`")
        w(f"- Source: {c['source']}")
        if not c["files"]:
            w("- Licence files: none found")
        if not c["own_files"]:
            w(f"- The package has no licence file. Copyright holders: {describe_holders(c['holders'])}")
        for fname, text in c["files"]:
            if text in shared_id:
                w(f"- `{fname}`: same text as [Text {shared_id[text]}](#text-{shared_id[text]})")
            else:
                w(f"- `{fname}`:\n")
                w(fence(text))
        w("")

    w("## Shared texts\n")
    for t in shared:
        n = shared_id[t]
        title = next((ln.strip() for ln in t.splitlines() if ln.strip()), "")[:80]
        w(f'### <a id="text-{n}"></a>Text {n}: {title}\n')
        w(f"Used by {len(uses[t])} files: " + ", ".join(
            f"{c['name']} {c['version']} (`{f}`)" for c, f in uses[t]) + "\n")
        w(fence(t))
        w("")

    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text("\n".join(out), encoding="utf-8")

    print(f"{len(crates)} crates, {len(shared)} shared texts, {sum(1 for c in crates for _ in c['files'])} licence files "
          f"-> {output}", file=sys.stderr)
    for expr, n in sorted(counts.items(), key=lambda kv: (-kv[1], kv[0])):
        print(f"  {n:4d}  {expr}", file=sys.stderr)
    print(f"{len(no_file)} crate(s) ship no licence file; texts filled in", file=sys.stderr)
    print(f"needs a look: {len(incompatible)} licence(s), {sum(len(c['notes']) for c in noted)} text(s) filled in "
          f"from elsewhere, {len(no_holder)} without a copyright holder", file=sys.stderr)
    for c, why in incompatible:
        print(f"  {c['name']} {c['version']}: {c['expr'] or '(none)'}: {why}", file=sys.stderr)
    for c in noted:
        for note in c["notes"]:
            print(f"  {c['name']} {c['version']}: {note}", file=sys.stderr)
    for c in no_holder:
        print(f"  {c['name']} {c['version']}: no copyright holder named", file=sys.stderr)


def cargo_metadata(root, platforms):
    env = dict(os.environ)
    env["PATH"] = os.path.expanduser("~/.cargo/bin") + os.pathsep + env.get("PATH", "")
    cmd = ["cargo", "metadata", "--format-version", "1", "--locked", "--offline"]
    for platform in platforms:
        cmd += ["--filter-platform", platform]
    r = subprocess.run(cmd, cwd=root, env=env, capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit("error: cargo metadata failed:\n" + r.stderr)
    return json.loads(r.stdout)


def reachable(nodes, start):
    """Package ids reachable from start through normal (not dev, not build) dependencies."""
    seen = {start}
    stack = [start]
    while stack:
        for dep in nodes[stack.pop()]["deps"]:
            # kind None is a normal dependency; "dev" and "build" are the others.
            if not any(k["kind"] is None for k in dep["dep_kinds"]):
                continue
            if dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                stack.append(dep["pkg"])
    return seen


def normalise_expr(expr):
    if not expr:
        return None
    expr = expr.strip()
    # Older crates write "MIT/Apache-2.0" for "MIT OR Apache-2.0".
    expr = re.sub(r"\s*/\s*", " OR ", expr)
    return " ".join(expr.split())


def authors(p):
    """The names in Cargo.toml's authors, without e-mail addresses."""
    names = (re.sub(r"\s*<[^>]*>", "", a).strip() for a in p.get("authors") or [])
    return [n for n in names if n]


def project(p):
    """host/owner/repo of the crate's repository (or homepage), to tell crates from the same project."""
    url = (p.get("repository") or p.get("homepage") or "").strip().lower()
    m = re.match(r"(?:git\+)?(?:https?|git)://(?:www\.)?([^/]+)/([^/]+)/([^/#?]+)", url)
    if not m:
        return None
    return f"{m.group(1)}/{m.group(2)}/{m.group(3).removesuffix('.git')}"


def source_headers(src_dir):
    """(holders, licence files) from the comments at the top of the crate's .rs files: the names in their copyright
    lines, and the files that "found in the FILE file" points to."""
    holders, refs = set(), set()
    for path in sorted(src_dir.rglob("*.rs")):
        if any(part in ("tests", "benches", "examples", "target") for part in path.relative_to(src_dir).parts[:-1]):
            continue
        try:
            with open(path, encoding="utf-8", errors="replace") as f:
                head = [next(f, "") for _ in range(25)]
        except OSError:
            continue
        comments = []
        for line in head:
            m = re.match(r"\s*(?://+!?|/\*+!?|\*+(?!/))(.*)", line)
            if m:
                comments.append(m.group(1).rstrip("*/ \n"))
        for text in comments:
            m = re.match(r"\s*Copyright\b(.*)", text)
            if m:
                name = re.sub(r"\(c\)|©|\b\d{4}\b(\s*-\s*(\d{4}|present))?|[,.]?\s*All rights reserved\.?", "",
                              m.group(1), flags=re.IGNORECASE)
                name = name.strip(" ,.-")
                if re.search(r"[A-Za-z]", name):
                    holders.add(name)
        joined = " ".join(comments)
        refs.update(re.findall(r"found in\s+the\s+((?:LICEN[SC]E|COPYING)[\w.\-]*)\s+file", joined,
                               re.IGNORECASE))
    return sorted(holders), sorted(refs)


def licence_ids(expr):
    """The licence ids in an SPDX expression, without operators, brackets or WITH exceptions."""
    out, after_with = [], False
    for tok in re.findall(r"[^\s()]+", expr or ""):
        if tok.upper() in ("AND", "OR"):
            continue
        if tok.upper() == "WITH":
            after_with = True
            continue
        if not after_with and tok not in out:
            out.append(tok)
        after_with = False
    return out


def standard_texts(crates):
    """{licence id: (text, where it was taken from)}: the most common unfilled text of each among the crates' own files."""
    rules = {
        "MIT": (r"LICEN[SC]E[-_.]MIT", lambda t: t if t.lstrip().startswith("Permission is hereby granted") else None),
        "Apache-2.0": (r"LICEN[SC]E[-_.]APACHE",
                       lambda t: t if t.lstrip().startswith("Apache License") and "Version 2.0, January 2004" in t
                       and "[yyyy] [name of copyright owner]" in t and "END OF TERMS AND CONDITIONS" in t else None),
        "Zlib": (r"LICEN[SC]E[-_.]ZLIB",
                 lambda t: t[t.index("This software is provided 'as-is'"):]
                 if "This software is provided 'as-is'" in t else None),
    }
    out = {}
    for ident, (name_re, pick) in rules.items():
        seen = defaultdict(list)
        for c in crates:
            if not c["own_files"]:
                continue
            for fname, text in c["files"]:
                if re.match(name_re, Path(fname).name, re.IGNORECASE):
                    body = pick(text)
                    if body:
                        seen[body].append(f"{c['name']} {c['version']} `{fname}`")
        if seen:
            body = sorted(seen, key=lambda t: (-len(seen[t]), t))[0]
            where = seen[body]
            more = f" and {len(where) - 1} other file(s)" if len(where) > 1 else ""
            note = "" if ident != "Zlib" else " (from \"This software is provided\" on; the holders are given per crate)"
            out[ident] = (body, f"{where[0]}{more}{note}")
    return out


def known_notices(root):
    """{file name: (description, text, where it was taken from)} for KNOWN_NOTICES."""
    return {name: (desc, clean((root / path).read_text(encoding="utf-8")), f"{path}, copied from {url}")
            for name, (desc, path, url) in KNOWN_NOTICES.items()}


def holders(c, crates):
    """[(where, [names])] for a crate that ships no licence file."""
    out = []
    if c.get("borrowed"):
        s = c["borrowed"]
        lines = []
        for _, text in s["files"]:
            for line in text.splitlines():
                line = line.strip()
                if not re.match(r"(Copyright|\(C\))\s", line) or "[" in line:
                    continue
                name = re.sub(r"^Copyright\s*|\(c\)|©|\b\d{4}\b(\s*-\s*\d{4})?|[,.]?\s*All rights reserved\.?", "",
                              line, flags=re.IGNORECASE).strip(" ,.-")
                if name and name not in lines:
                    lines.append(name)
        if lines:
            out.append((f"in the licence files of {s['name']} {s['version']}", lines))
    if c["authors"]:
        out.append(("in its Cargo.toml", c["authors"]))
    if c["headers"]:
        out.append(("in its source files", c["headers"]))
    if not out and c["project"]:
        same = [s for s in crates if s is not c and s["project"] == c["project"] and s["authors"]]
        names = []
        for s in same:
            names += [a for a in s["authors"] if a not in names]
        if names:
            out.append((f"the Cargo.toml authors of the other crates from {c['project']}", names))
    return out


def describe_holders(found):
    if not found:
        return "none named"
    return "; ".join(f"{', '.join(names)} ({where})" for where, names in found)


def describe_source(source):
    if source.startswith("registry+"):
        return "crates.io" if "crates.io" in source else source[len("registry+"):]
    if source.startswith("git+"):
        url, _, rev = source[len("git+"):].partition("#")
        return f"{url.split('?')[0]} at {rev[:12]}" if rev else url
    return source


def find_licence_files(src_dir, license_file, source):
    """[(relative name, text)] from the crate's folder; for a git checkout, also its repository root."""
    found = {}
    folders = [src_dir]
    if source.startswith("git+"):
        # A crate in a git repository often keeps the licence at the top of the repository:
        # ~/.cargo/git/checkouts/<name-hash>/<rev>/...
        parts = src_dir.parts
        if "checkouts" in parts:
            repo = Path(*parts[: parts.index("checkouts") + 3])
            p = src_dir
            while p != repo and repo in p.parents:
                p = p.parent
                folders.append(p)
    wanted = []
    if license_file:
        wanted.append(Path(license_file))
    for folder in folders:
        for entry in sorted(folder.iterdir(), key=lambda e: e.name):
            if entry.is_file() and LICENCE_FILE.match(entry.name):
                wanted.append(entry.relative_to(src_dir) if folder == src_dir else entry)
    for rel in wanted:
        path = rel if rel.is_absolute() else src_dir / rel
        if not path.is_file():
            continue
        name = str(rel) if not rel.is_absolute() else f"(repository root)/{path.name}"
        text = clean(path.read_bytes().decode("utf-8", errors="replace"))
        if text.strip() and name not in found:
            found[name] = text
        # Two names with identical text in one crate (LICENSE and LICENSE.txt) are kept: they are its own files.
    return list(found.items())


def clean(text):
    """Line endings to \\n and no trailing whitespace at the end; the rest verbatim."""
    return text.replace("\r\n", "\n").replace("\r", "\n").rstrip() + "\n"


def fence(text):
    longest = max((len(m) for m in re.findall(r"`+", text)), default=0)
    ticks = "`" * max(3, longest + 1)
    return f"{ticks}text\n{text}{ticks}"


def evaluate(expr):
    """(ok, unrecognised ids) for an SPDX expression: OR needs one side to be ok, AND needs both."""
    tokens = re.findall(r"\(|\)|[^\s()]+", expr)
    pos = 0

    def peek():
        return tokens[pos].upper() if pos < len(tokens) else None

    def take():
        nonlocal pos
        pos += 1
        return tokens[pos - 1]

    def parse_or():
        ok, bad = parse_and()
        while peek() == "OR":
            take()
            ok2, bad2 = parse_and()
            ok, bad = (ok or ok2), ([] if (ok or ok2) else bad + bad2)
        return ok, bad

    def parse_and():
        ok, bad = parse_atom()
        while peek() == "AND":
            take()
            ok2, bad2 = parse_atom()
            ok, bad = (ok and ok2), bad + bad2
        return ok, bad

    def parse_atom():
        if peek() is None:
            raise ValueError("unexpected end")
        tok = take()
        if tok == "(":
            ok, bad = parse_or()
            if peek() != ")":
                raise ValueError("missing )")
            take()
            return ok, bad
        if tok in (")",) or tok.upper() in ("AND", "OR", "WITH"):
            raise ValueError(f"unexpected {tok}")
        ident = tok
        if peek() == "WITH":  # an exception only adds permissions to the licence before it
            take()
            exc = take()
            ident_text = f"{ident} WITH {exc}"
        else:
            ident_text = ident
        ok = ident.lower() in ALLOWED
        return ok, [] if ok else [ident_text]

    ok, bad = parse_or()
    if pos != len(tokens):
        raise ValueError(f"unexpected {tokens[pos]}")
    return ok, bad


if __name__ == "__main__":
    main()
