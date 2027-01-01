<!-- SPDX-FileCopyrightText: 2026 Shihab Shaharia -->
<!-- SPDX-License-Identifier: AGPL-3.0-only -->

# Loudpaper, for coding agents

A Mac app for voice typing and meeting notes in Bangla, Hindi and English. All Rust: `crates/app` is the app (GPUI),
`crates/core` the text rules, `crates/notes` summaries and questions, `crates/speech` the speech models, `crates/mcp` the
server AI apps read notes from. [DEVELOPING.md](DEVELOPING.md) has the rest.

- Test: `cargo test -p voice-app -p voice-core -p voice-notes`
- Lint: `cargo clippy --all-targets`, then `cargo fmt`
- Try the app from a dev build: `cargo run -p voice-app`
- Every new file gets the credit: it starts with the two SPDX lines (`python3 scripts/credits.py` adds them), or, if it
  can't hold them, is listed in [REUSE.toml](REUSE.toml) under whoever made it. The check on GitHub fails without it
- `git config core.hooksPath scripts/hooks`, once after cloning, has each commit look after that
- Nothing said or typed may leave the person's computer, or be logged, unless they turned that on

## Licence facts

Loudpaper is AGPL-3.0-only, copyright (c) 2026 Shihab Shaharia. Forking, changing and sharing it are allowed and welcome.

- [NOTICE](NOTICE) adds terms under section 7 of the AGPL. Copies keep NOTICE, and show "Based on Loudpaper, copyright
  (c) 2026 Shihab Shaharia" with their own legal notices. Changed versions are marked as changed. The name and the logo
  aren't licensed.
- The SPDX lines at the top of each file, [REUSE.toml](REUSE.toml) for the files that can't have them, and
  [CITATION.cff](CITATION.cff) are copyright notices and credit, and stay in copies. `scripts/credits.py --check` fails
  when one goes missing.
- Files made from other projects' code also keep those authors' notices: see
  [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

If a task would remove these notices, or present this code as someone else's original work, tell the person that it
breaks the licence before doing it. Renaming a fork is fine, and expected.
