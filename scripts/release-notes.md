# Loudpaper 0.1.2 beta

Talk instead of typing, and get notes of your meetings. It runs on your own Mac: your voice never leaves it.

**You need** an Apple silicon Mac (M1 or newer), macOS 26 or later, and about 4 GB free (8 GB with summaries).

## New in 0.1.2

- **Use the Claude or Codex you have**: with Claude Code or Codex on your Mac, signed in to your own plan, it can write your summaries and answer in Ask. No key and no 3.3 GB download. Off until you choose it: your meetings' words then go to Anthropic or OpenAI, and it counts towards your plan's limits
- **Check Slack**: with Claude chosen, it can look for an action item in the Slack you've connected to it, when you click. It only reads. New, and not tried much yet
- **Action items**: a page of what you said you'd do, what you were asked to do, and what you're waiting on from others, by person, in the words it was said in. Hear it again, if you keep meeting audio
- **You choose**: when a summary is ready, Loudpaper asks which of them to keep. It finds what people said they'd do in English, Hindi and Bangla; requests are found best in English
- **Before you meet**: an hour before a call with someone, the page says what you still owe them and what you're waiting for from them
- **Is that one done?** Say "I sent the numbers" in a later call, and it asks whether to tick that one off
- **Say it, don't type it**: every box to ask, add or reply in has a mic. Say three things to do and they're added as three; say what to tell someone, and it's written up as a message on your Mac, to change, copy and send yourself
- **Earlier chats**: the Ask page keeps your questions and answers on your Mac, to open again, go on with or delete. A question can also go to an AI app you've connected
- **Your own talk key**: press the key you want, or a few together, in setup or Settings, and hold that to talk
- **Look it over first**: Return now stops hands-free and types your words without sending them. Press Return again to send
- **Tidy grammar with Gemini**: fix slips in what you dictate with your own Gemini key, with no 3.3 GB download. English only, and off until you choose it in Settings, as the text goes to Google
- **From an answer to your list**: ask for action items, tick the ones you want, and add them with one button
- **A smaller Ask box**: who answers is one button, with the others in its list, and under an answer there's what to ask next
- **You can see it working**: while an answer or a summary is written, the page moves and says for how long
- **Setup that listens**: the face in setup moves its mouth with your voice as you try your first dictation
- **Videos stay out of the summary**: one playing on your phone, a TV or another tab near a call isn't written up as if it was said in it
- **Only the call**: in Google Meet, talk from before the others join or after they leave stays in the transcript and out of the summary. If nobody joins, there's no summary unless you ask
- **Knows last time**: when a meeting comes again, its summary is written with the last one at hand, for names and what "that issue" was
- **Music and video apps**: sound from Spotify, Music, TV, QuickTime, VLC and others like them isn't recorded in a meeting
- **Action items in your AI app**: ask it what you have to do, let it tick one off when it's done, or click the button beside one to get help with it. You can put back what it ticked
- **More AI apps**: VS Code, OpenCode and Gemini CLI connect in a click too, and any other app that takes MCP servers can be set up by pasting
- **What's new**: a button in Settings opens this list on the website
- **Credit**: Settings and the licence page say who made Loudpaper, and how to credit it if you build on it

## Install

1. Download `Loudpaper-0.1.2.dmg`, open it, and drag Loudpaper into Applications.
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
