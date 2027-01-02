# Loudpaper 0.2.0 beta

Talk instead of typing, and get notes of your meetings. It runs on your own Mac: your voice never leaves it.

**You need** an Apple silicon Mac (M1 or newer), macOS 26 or later, and about 4 GB free (8 GB with summaries).

## New in 0.2.0

- **Quicker English**: a new speech model, Cohere Transcribe 2.0 Nano, for dictation and meetings. In our tests on one Mac, against Parakeet, the model before, it read 10 seconds of speech in 0.8 seconds instead of 1.6, took about 40% less memory, and got a third fewer words wrong with other voices behind. Clear English is as good as before. It downloads by itself, and English goes on working with the one you have until it's in, which needs 3 GB free. Parakeet is still there to choose in Settings
- **Better Bangla and Hindi**: a new speech model for each, for dictation and meetings. In our test on recordings of people reading aloud, about a quarter fewer Bangla words came out wrong, and an eighth fewer in Hindi. Mixing languages inside one sentence is still less reliable. Sentences now get commas and full stops
- **Quieter while you talk**: music, videos and calls can go down while you dictate, and come back to where they were. Off until you turn it on in Settings, under Sound, where you choose how quiet and can try it
- **Settings you can find your way in**: six pages, General, Dictation, Sound, Words, Meetings and AI. Type an everyday word like "music" or "dark" in the new search box, or in ⌘K, and it takes you to the setting
- **New icons**: clearer ones all through the app
- **Quicker answers from Claude and Codex**: Loudpaper finds the right meetings first and sends them along, so there’s less to wait for, and Claude’s answer shows as it’s written
- **Tidy grammar with Claude**: fix slips in what you dictate with your own Claude, in about a second. English only, and off until you choose it in Settings, as the text goes to Anthropic
- **Nothing you said is lost**: if Loudpaper closes before a dictation is typed, it offers to finish it next time. The sound waits on your Mac only, and is deleted once the words are typed, or after a day
- **Smaller downloads**: on a new Mac, English went from 830 MB to about 500 MB, Hindi from 1.3 GB to about 165 MB, and Bangla from 268 MB to about 170 MB. On a Mac that had Loudpaper before, the old Bangla and Hindi models are removed by themselves, and the old English one stays as a spare
- **Ticking off feels like something**: the circle pops, a line runs through the words, and the day's tally gets a dot. Finish everything and the face is happy for you. With two soft sounds, which the Sounds switch in Settings turns off
- **A week to look back on**: the Action items page shows what you finished day by day, with a bar for each of the last seven days
- **Find a call quickly**: each one shows the app it was in and how long it took, and a call with one person goes by their name. Buttons on Home show only WhatsApp, Google Meet or Slack calls, and search knows the app too
- **Who was this?** A call whose other person isn't known asks once, right in the list
- **More like a Mac app**: undo and redo in every box, the Mac's usual editing keys, a full menu bar with shortcuts, and right-click menus on meetings, folders and text
- **Works without the mouse**: Tab goes from button to button, Return or Space presses, and arrows and Page Down scroll. Buttons, lists and boxes have names for VoiceOver to read
- **Small things**: scrollbars you can drag, switches that slide, a window that opens where you left it, and an Ask page ready to type in
- **Fixed**: losing the internet during a download made Loudpaper give up on it, on macOS 27. It now goes on once the internet is back
- **Fixed**: spoken commands in Bangla and Hindi with an English word in them, like "undo करो" or "screenshot নাও", were often typed instead of done
- **Fixed**: the box that offers to join a meeting moved down for other apps' messages and stayed there. Now it goes back up once they've gone

## Install

1. Download `Loudpaper-0.2.0.dmg`, open it, and drag Loudpaper into Applications.
2. Open Loudpaper. macOS says it can't check the app. Click **Done**.
3. Open **System Settings > Privacy & Security**, scroll down, and click **Open Anyway**.
4. Follow the setup. It asks which languages you speak, and downloads their speech models: 500 MB for English, 170 MB
   more for Bangla, 165 MB more for Hindi.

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
- The new English model has faults of its own. With other people talking behind you, it can write words that weren't yours. A word from your own list sometimes appears where nobody said it. Now and then a short stretch comes out as the same two or three words repeated. We tested it on one Mac, not after sleep, and had no exact record of real meetings to check its lines against. If lines look wrong, choose Parakeet in Settings, and tell us.

Tell people when you're taking notes of a call. Many places require everyone's agreement.
