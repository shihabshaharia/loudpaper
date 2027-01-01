# Loudpaper 0.1.3 beta

Talk instead of typing, and get notes of your meetings. It runs on your own Mac: your voice never leaves it.

**You need** an Apple silicon Mac (M1 or newer), macOS 26 or later, and about 4 GB free (8 GB with summaries).

## New in 0.1.3

- **No more crash on mixed words**: a word with English and Bangla or Hindi letters in it, like "app-টা", closed Loudpaper and lost what you'd said
- **No more stuck dictations**: some Bangla and Hindi went on being read for ever. If reading ever stops answering, it's now stopped and tried again
- **Allowing typing on macOS 27.3**: the list in System Settings has changed, and setup now shows how to add Loudpaper to it
- **Scrolling up stays up**: with the cursor at the end of a long question or note, the box kept jumping back down

## Install

1. Download `Loudpaper-0.1.3.dmg`, open it, and drag Loudpaper into Applications.
2. Open Loudpaper. macOS says it can't check the app. Click **Done**.
3. Open **System Settings > Privacy & Security**, scroll down, and click **Open Anyway**.
4. Follow the setup. It asks which languages you speak, and downloads their speech models: 830 MB for English, 268 MB
   more for Bangla, 1.3 GB more for Hindi.

## What's in it

- Dictation into any app: hold Fn and talk, or pick another key in setup. With Space it's hands-free
- Live notes of your calls, with speakers told apart and no bot joining
- Resume: if your Mac restarts during a call, Loudpaper asks whether to go on in the same notes
- Optional summaries, and questions about your meetings: by the Claude Code or Codex you already have (recommended: no download, but your meetings' words go to Anthropic or OpenAI), by Google with your own Gemini key, or all on your Mac (3.3 GB more)
- Bangla and Hindi dictation

## New versions

They come by themselves. Loudpaper asks GitHub once a day, downloads a new version, and puts it in place the next time it restarts, or when you click **Restart to update** on Home or in its menu. Your notes and settings stay. You can turn this off in Settings.

## Found a problem?

In Loudpaper, open Settings and click **Report a problem**. Now and then it also asks how a dictation went, and under each summary whether it was right: a thumbs down opens the same page, filled in. Nothing is sent until you post it, and you can turn the asking off in Settings. Anyone can read what you write there, so leave out private parts of your meetings.

## Known problems

- Without headphones, short words from the other side can show up as yours.
- Names are read from Google Meet in Chrome or Arc, and from Slack. Everywhere else, WhatsApp and Safari included, people are Speaker 1, 2, 3. Click one to name it, and Loudpaper knows that voice next time. In group calls, many lines can stay Speaker 1, 2, 3.
- Google Meet's names are only read while its tab is the one showing in its window: keep Meet in a window of its own.
- Switching to other headphones or speakers during a call may stop the other side being heard. If it does, stop the notes and start them again.
- Summaries, by the small model on your Mac above all, make mistakes: a wrong name, a decision nobody made, a step left out. Calls that mix Hindi and English get more of them. Check a summary against the transcript before you act on it or send it to anyone.
- Claude and Codex count what they write for Loudpaper towards your plan's limits. When a limit is reached, try again later.
- Calls that mix Bangla and English are experimental: expect wrong words.

Tell people when you're taking notes of a call. Many places require everyone's agreement.
