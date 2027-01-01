<!-- SPDX-FileCopyrightText: 2026 Shihab Shaharia -->
<!-- SPDX-License-Identifier: AGPL-3.0-only -->

# Developing Loudpaper

All Rust: GPUI for the screens, sherpa-onnx for speech, llama.cpp for summaries. The crates still carry the working name,
voice-app. It has only been tried on macOS 27; the bundled llama-server is built for 26.

## Status

| Part | State |
| --- | --- |
| `crates/core`: text cleanup, own-word spelling, built-in vocabulary, dictation session, command router, hands-free states, transcript, voice grouping | Working |
| `crates/speech`: silence filter, Parakeet, voiceprints | Working |
| Dictation: hold Fn, or Fn+Space for hands-free (Space any time while Fn is down); spoken commands (send it, open Slack, undo, new tab, volume 50, press command c, start notes…) | Working in English. Bangla and Hindi can be chosen in Settings: no punctuation yet. "English + বাংলা" tells the two apart per dictation. Tabs, sound, screen, keys and notes only after "Benji" |
| The pill: which microphone it hears, with a list to change it there, buttons to end or cancel hands-free, Undo, recent dictations, and warnings for a silent microphone, a closed lid or a microphone another app keeps to itself | Working on a Mac; the lid and the other app not yet tried for real |
| Wake word "Benji": say it, then a command or something to type; the pill shows when it's listening | Working; off until turned on, as the microphone stays open |
| The meeting bar at the right edge of the screen: how long and which meeting, what's being said, changing the microphone during the meeting, Stop; and boxes that ask whether to take notes of a call, and whether it ended | Working, on real calls in Google Meet, Slack and WhatsApp |
| Coming up, on Home: the next 5 meetings of the coming week from the Mac's own calendar, with Join for Google Meet, Slack, WhatsApp, Zoom and Teams links from 15 minutes before | Working with a real calendar on one Mac. Only reads, and only once connected from Home or Settings > Meetings. A Google or Outlook calendar has to be added to the Mac first, under Internet Accounts |
| Settings, inside the main window: General, Dictation, Meetings, Words, and which letters each app gets | Working. "Open when the Mac starts" is built but hasn't been tried through a real restart. Bijoy and Kruti Dev aren't built, so they aren't offered |
| Light and dark look | Working: the same as the Mac, or always light or dark. The main window, setup, the call messages and the open meeting bar follow it. The pill and the small bar are always dark |
| Setup window | Working, with made-up permissions. Real permission prompts not yet clicked through on a new Mac |
| Meeting notes: microphone and the Mac's own sound, live transcript, speaker names (regrouped when the meeting ends), echoes left out | Working on real calls. Going on with one after the app closed during it is tested with made-up meetings only. Names come from Google Meet and Slack windows, and from voices named before; in group calls many lines can stay Speaker 1, 2, 3 |
| Main window: meetings by day and by folder, each with its summary and what was said; search (⌘K); Ask about one meeting, a folder or all, with sources (⌘J) | Working with a local model (Gemma 4 E2B through llama.cpp's llama-server, which comes inside the app), or Gemini with their own key: right on two long made-up meetings where the local model got numbers wrong |
| Notes of your own, written during a call or after it, shown among the summary's lines. Ask reads them, for one meeting and across them; the summary doesn't | Working |
| The last 500 dictations to copy again (`Dictations.txt`, never what went into a password field), and deleted meetings to put back from the Mac's Trash | Working |
| Bangla and Hindi speech models | Chosen on synthetic voices (AI4Bharat's IndicConformers). Both are built in for dictation |
| Windows | Not built or tried yet |

## Build

Needs Rust; `rust-toolchain.toml` picks the version. If `cargo` isn't found, run `. "$HOME/.cargo/env"` first.

    scripts/fetch-models.sh         # 500 MB of speech models, into models/: enough for the app
    scripts/fetch-models.sh compare # 490 MB more, for the tests and hands-free example
    scripts/fetch-language-models.sh indic-bn  # 137 MB more, for Bangla dictation
    scripts/fetch-language-models.sh indic-hi  # 137 MB more, for Hindi dictation
    scripts/fetch-language-models.sh voxlingua # tells Bangla from Hindi when several languages are chosen
    scripts/fetch-language-models.sh tiny      # Whisper tiny, tells English from the others
    scripts/fetch-language-models.sh hinglish  # 952 MB more: English said inside Hindi comes out in English
    cargo test -- --include-ignored # everything, with the real models

Run the Mac app:

    scripts/bundle-mac.sh && open /Applications/Loudpaper.app

The first dictation asks for the microphone. To let it paste for you, turn it on in System Settings → Privacy & Security
→ Accessibility; until then the words are copied and you press ⌘V.

Run the app on a recording instead of the microphone, printing the text instead of typing it:

    cargo run -- --demo recording.wav

Try hands-free mode on a recording (16 kHz mono WAV):

    cargo run -p voice-speech --example hands_free -- Benji recording.wav

Other ways to start it: `--settings` opens the main window at Settings, `--set-up` the setup window with every step, `--meeting [SECONDS]` starts
meeting notes, and stops them after so many seconds if given, and `--meetings` opens the main window
(`LOUDPAPER_MEETINGS=<folder>` shows another folder). Settings, words and meeting notes live in `~/Library/Application Support/Loudpaper/`.

## Decisions

- **`crates/core` has no dependencies.** It takes time and text in and gives back what to do, so it can be tested without
  a microphone, a screen or permissions.
- **GPUI comes from `gpui-pre` 0.3.16**, a snapshot of Zed's code that gpui-component 0.13 is made for. It is published
  by Jason Lee, not by Zed. Zed's own `gpui` 0.3.0 can't be mixed with it. The component kit isn't used yet, so switching
  is still easy.
- **Shaders compile when the app starts** (`runtime_shaders`), so building doesn't need Xcode's Metal Toolchain.
- **`send it` only counts as a whole sentence**, so "I'll send it tomorrow" never presses Enter.
- **Sentences start 0.3 s before the silence filter says so.** It clips soft openings, which turned "I'll send it" into
  "send it".
- **Bangla is typed word for word.** Yogurt's stutter removal would break ordinary doubled words like আস্তে আস্তে.

## Not tried yet

- More than a first try: holding Fn, talking and having it pasted has worked on one Mac, in English.
- Fn on other Macs. macOS also acts on Fn by itself (emoji picker, input source or dictation), so System Settings > Keyboard >
  "Press globe key to" has to be "Do Nothing", or another key held. Setup and Settings lead people to both.
  Loudpaper also holds back the key macOS sends for it (0xB3); whether that's enough without the setting isn't known yet.
- That the pill never takes the cursor away from the app being typed into.

## Accessibility permission

Pasting needs it, and the app may have to be reopened after it's turned on. `scripts/bundle-mac.sh` signs with an Apple
Development certificate when there is one, so the permission should last between builds. Signed ad hoc, every rebuild
loses it while the old switch still looks on. To start again:

```sh
tccutil reset Accessibility local.voice-app
```

From macOS 27.3 the page is called System & App Protection Override. Its list has no switches, and macOS neither asks nor
adds an app: the person does, with +. So setup shows other steps there (`is_added_to_a_list` in `onboarding.rs`), and asks
in the way that puts the app under "Recently Requested". On earlier versions nothing changed.

macOS doesn't say whether a paste arrived. Once a copy that was open while its files were replaced pasted nothing and
said nothing, so the script closes the running copy first. The app looks in the text box for the words, and where it can't
find them or may not look, the pill says how to paste them by hand.

## Names and words

**Names and words…** in the menu opens Settings > Words, where names are added and taken off. They're kept in a text file,
one name or word on each line, which can be opened from there too (`LOUDPAPER_WORDS` points elsewhere). The
speech model gets them as hints, which fixes most names that are said the way they're spelled. For the rest, put what the
name comes out as after a colon, `Siobhan: Shevaun`, and it is always replaced. Changes work from the next dictation.

The list also grows by itself. For a minute after pasting, the app looks at that one text box twice a second. When a word
in the dictation is changed to one that isn't everyday English, it goes on the list. It is also replaced from then on if
what was heard isn't a real word: "Shevaun" is, "pie" isn't, so "pie" still works. Nothing else from the box is kept, and
password fields are never read. This needs the same Accessibility permission as pasting. The log says `fixes: can't read
this text box` for apps that don't share their text; terminals and very long documents are among them. Electron apps are
asked to share it (`AXManualAccessibility`), which none has been tested with yet. Onboarding must explain all this, with a
way to turn it off.

The hint strength is set in `transcriber.rs`. 1.5 fixed most names without adding mistakes. From 2 up, the model filled
silence with a name from the list, sometimes dozens of times.

## Built-in vocabulary

The app knows about 3,800 names, apps, tech terms and Desi words out of the box (`crates/core/data`, built by
`scripts/vocabulary/build.py` from the lists beside it). They are only respelled exactly as listed, never one letter off,
and only as whole words between spaces or punctuation, so paths, flags, addresses and words in capitals stay as they are.
Entries that are also everyday English (Cursor, Linear, Robin, LINE) are left out. Run over 94,000 words of manual pages
and docs, the only changes were the intended ones: ssh to SSH, json to JSON, url to URL.

## Comparing speech models on a real voice

```sh
scripts/fetch-models.sh compare
mkdir -p recordings
open /Applications/Loudpaper.app --args --keep "$PWD/recordings"   # quit the app first
# hold Fn and read each line of scripts/voice-test.txt, then
cargo run -p voice-speech --example compare -- recordings scripts/voice-test.txt
```

Read each line as its own dictation, or the tool can't match it to a sentence. The app uses Parakeet v2 (English only)
because of this test: on one 107 s recording of 182 words, v2 differed from the script in 13 and v3 in 34, and v3 left
out a whole sentence. The speaker's own stumbles count in both.

`--keep` saves every dictation as a WAV file, so quit and reopen the app normally afterwards. `recordings/` is never
committed.

## Giving the app to others

Apps from outside the App Store need Apple's paid membership (Developer ID and notarization) to open without a warning.
Until then people have to allow the app themselves in System Settings > Privacy & Security > Open Anyway.

    scripts/release-mac.sh          # makes dist/Loudpaper-VERSION.dmg, and checks it

It signs with Loudpaper's own key, which isn't in this repository. Every version has to be signed with the same one:
the app only updates itself to a copy signed with it, and macOS keeps Accessibility allowed by it. For an app of your
own, make another key and put its fingerprint in `SIGNED_WITH` in `crates/app/src/updates/place.rs`.

Before each release:

1. In [CHANGELOG.md](CHANGELOG.md), "Next" becomes the version, with its date. New things are added to "Next" as they're
   made, in words for the people who use it.
2. Decide what of it deserves a place on the landing page and in the README, not only in the list: something people
   would choose Loudpaper for, or that makes a sentence there untrue. Put it there, in all three languages, and say so in
   the version's "elsewhere" line.
3. `python3 scripts/whats-new.py` copies the version's list into the README and the release notes. The website's /new
   page is made from the same file by `scripts/site-pages.py`.
4. `scripts/release-mac.sh` stops if any of this is missing.

A release is found by its tag, exactly `vVERSION`, and its file has to be called `Loudpaper-VERSION.dmg`.

## Open questions

- **Wake-word model licence.** Settled by not using it: the app reads the wake word from the speech model's text. Only
  the `wake_eval` tester still uses the keyword model, trained on GigaSpeech (non-commercial terms).
- **Learning from fixes.** Only tried in a plain Mac text box, not yet in Slack, Chrome or the Claude app. A pause of 3 s
  halfway through typing a correction can put the half-typed word on the list, and only editing the list takes it off.
  A name heard as everyday words ("shove on" for Siobhan) is put on the list as a hint, but never replaced: those
  words may be meant. Hints can carry their own strength in sherpa-onnx, which may help such names more than raising the
  strength for all (from 2 up, the model invents words in silence).
- **Which model hears commands.** Dictation uses Parakeet v2, but on four computer voices v2 misheard short commands that v3
  got right ("Sunday" for "send it", "Open Sack" for "open Slack"). Both missed some "undo" and "paste". The hands-free
  example and test stay on v3. Shipping both doubles the download, so try matching near-misses first.
- **Memory.** Measured on an M3 Pro: Parakeet is 670 MB on disk but takes about 1.1 GB once loaded, and a 34 s dictation
  adds about 350 MB that stays. Dropping the recognizer inside the app doesn't give it back: 800 MB to 1.2 GB was still
  held afterwards, over three rounds. So the model should run in a helper process that quits after a quiet spell. Loading
  takes 0.7 to 1.4 s and can start at the key press, while the person is still talking. Also worth trying: the 110M
  Parakeet, reading long dictations in pieces, and ONNX Runtime's `session.disable_prepacking`.
- **The clipboard** keeps the dictation after a paste. Yogurt puts the old contents back; that part isn't ported yet.
- **Wake words** are matched by how they sound in English spelling (Benji, Benjy, Bengie, "Ben G"). A name written in
  Bangla script needs a Latin spelling.
- **Echo in meeting notes.** Without headphones the microphone also hears the other side. Most of those copies are left
  out by comparing the words; short ones, a word or two, still show up as You.
- **Bundle identifier.** `scripts/bundle-mac.sh` keeps `local.voice-app` for the copy it was developed with, as macOS ties
  the permissions to it. The released app is `app.loudpaper.mac`.
- **Bangla command phrases** in `crates/core/src/router.rs` are a first draft and need native speakers to check them.

## Licence

GNU AGPL v3 only, see [LICENSE](LICENSE). Code ported from Yogurt keeps its MIT notice, see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
