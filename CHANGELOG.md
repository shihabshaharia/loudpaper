<!-- SPDX-FileCopyrightText: 2026 Shihab Shaharia -->
<!-- SPDX-License-Identifier: AGPL-3.0-only -->

# What's new in Loudpaper

Every version, newest first. The [download page](https://github.com/shihabshaharia/loudpaper/releases) has the files.

<!-- Written once, here: scripts/whats-new.py puts it in the README, the release notes and on the website. A line is
"- **Name**: what it does for people". Under each version, "elsewhere" says which of it the landing page and README show
too, and what still has to be put there. A release stops while that line is missing or says "to do". -->

## 0.2.0 (2 January 2027)

<!-- elsewhere: README, landing page (in three languages) and llms.txt have the new download sizes, and that Bangla and Hindi now get punctuation; the landing page's story stays as it is; the privacy page says a dictation's sound is on the Mac until its words are typed; the README's pictures of the app are still of 0.1.0 -->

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

## 0.1.3 (1 January 2027)

<!-- elsewhere: nothing for the landing page or the README's list: these are fixes -->

- **No more crash on mixed words**: a word with English and Bangla or Hindi letters in it, like "app-টা", closed Loudpaper and lost what you'd said
- **No more stuck dictations**: some Bangla and Hindi went on being read for ever. If reading ever stops answering, it's now stopped and tried again
- **Allowing typing on macOS 27.3**: the list in System Settings has changed, and setup now shows how to add Loudpaper to it
- **Scrolling up stays up**: with the cursor at the end of a long question or note, the box kept jumping back down

## 0.1.2 (30 December 2026)

<!-- elsewhere: README and landing page say that your own Claude or Codex can write summaries and answer, that action items have a page, that Ask can be spoken to, and that more AI apps connect and can tick one off; what leaves your Mac, in both and on the privacy page, says what goes to Google, Anthropic and OpenAI, and when; the README's pictures of the app are still of 0.1.0 -->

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

## 0.1.1 (30 December 2026)

<!-- elsewhere: nothing more needed for this version; Today and Copy link are looked at with the landing page's next change -->

- **Today**: Home shows your to-dos from the last two weeks of meetings with your own, and what was left from last time under your next meeting
- **Hands-free**: Return stops it, types, and sends
- **Coming up**: join any meeting at any time, and see the next one counting down in the menu bar
- **Folders**: Loudpaper suggests one for a meeting like earlier ones, and can put future ones there by itself
- **Copy link** on a meeting, to paste into Claude once it's connected
- **Tidy grammar and punctuation** before it types: English only, on your Mac, off until you turn it on in Settings
- GitHub now counts the daily look for a new version, so we know about how many Macs use Loudpaper. Nothing about you is sent, and it stops if you turn off looking for new versions

## 0.1.0 (28 December 2026)

<!-- elsewhere: all of it -->

- **The first version**, a beta
- **Dictation** into any app in English, Bangla and Hindi, in their own letters or in English letters
- **Meeting notes** without a bot in the call, with speakers told apart
- **Summaries and questions** about your meetings, by Google with your own Gemini key or all on your Mac
- **AI apps**: Claude, Codex and Cursor can read your meeting notes, once you turn it on
- **New versions** come by themselves
