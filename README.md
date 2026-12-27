<p align="center">
  <img src="crates/app/icon/loudpaper/voice-to-face.gif" width="440" alt="The bars of a voice become the Loudpaper face">
</p>

# Loudpaper: voice typing for Mac in Bangla, Hindi and English

**Free, open-source dictation and meeting notes that run on your own Mac.** Hold a key, talk, and your words land
wherever your cursor is. In calls, it writes down what each side says, without a bot joining. Your voice never leaves
your Mac.

**[Download for Mac](https://github.com/shihabshaharia/loudpaper/releases)** · Apple silicon, macOS 26 or later · No account, no subscription

![Loudpaper's Home: the next meeting with a Join button, and earlier meetings with one line of each summary](docs/pictures/home.png)

**This is a beta.** It has been used for real on one Mac so far, so expect rough edges.

## What it does

- **Voice typing in any app.** Hold Fn, talk, let go. Fn+Space keeps going hands-free. You can pick the right ⌥ or ⌘
  instead.
- **Bangla voice typing.** In Bangla letters, or in English letters (Banglish), as in chats: "ami ekhon".
- **Hindi voice typing.** In Hindi letters, or in English letters (Hinglish), as in chats: "lekin kal subah".
- **Meeting notes without a bot.** What each side of a call said, live, with speakers told apart, in Google Meet, Slack,
  WhatsApp and others. If your Mac restarts halfway through, it goes on in the same notes.
- **Summaries and questions.** What was decided and who does what, and answers about any meeting. Optional: with your
  own Gemini key (recommended, no download), or all on your Mac (3.3 GB more).
- **Meeting notes for your AI apps.** Claude, Codex and Cursor can read them over MCP, if you turn that on.

![A meeting in Loudpaper: what was decided, who does what, and what's still open](docs/pictures/meeting.png)

## Install Loudpaper on a Mac

You need a Mac with Apple silicon (M1 or newer), **macOS 26 or later**, and about 4 GB free (8 GB with summaries).

1. Download `Loudpaper-0.1.0.dmg` from the [Releases page](https://github.com/shihabshaharia/loudpaper/releases), open it, and drag Loudpaper into Applications.
2. Open Loudpaper from Applications. macOS says it can't check the app. Click **Done**.
3. Open **System Settings > Privacy & Security**, scroll down, and click **Open Anyway** beside Loudpaper.
4. Follow the setup. It asks which languages you speak, and downloads their speech models: 830 MB for English, 268 MB
   more for Bangla, 1.3 GB more for Hindi.

macOS asks for step 3 because Loudpaper isn't registered with Apple yet. Only the first time: new versions come by
themselves, and go in place when Loudpaper restarts.

## Questions

### Is Loudpaper free?

Yes. It's free and open source, with no account and no subscription. If you choose Gemini for summaries, you use your own
Google key, and Google's prices and limits apply to it.

### Does voice typing work offline?

Yes, once the speech models have downloaded. What you say is turned into text on your Mac, with no internet needed.

### Can I type Bangla by voice on a Mac?

Yes. Tick Bangla in setup or in Settings, and it downloads its speech model (268 MB). Choose Bangla letters or English
letters, for everywhere or app by app. There's no punctuation in Bangla yet, and Bijoy (SutonnyMJ) isn't supported yet.

### Can I type Hindi or Hinglish by voice on a Mac?

Yes. Tick Hindi, and it downloads its speech model (1.3 GB). Choose Hindi letters, or English letters for Hinglish.
There's no punctuation in Hindi yet, and Kruti Dev isn't supported yet.

### Can I switch between English, Bangla and Hindi?

Yes. Tick all the languages you speak, and each dictation is read in the one it sounds like. Mixing languages inside one
sentence is less reliable.

![Loudpaper's dictation settings: the key to hold, the microphone, and which letters Bangla and Hindi are typed in](docs/pictures/dictation.png)

### Does a bot join my meetings?

No. Loudpaper listens to your microphone and to your Mac's own sound, so nobody new shows up in the call. Tell people
you're taking notes: many places require everyone's agreement.

### Does it work on Windows, iPhone or an Intel Mac?

Not now. Only on Macs with Apple silicon.

### বাংলা

Loudpaper দিয়ে ম্যাকে বাংলা ভয়েস টাইপিং করা যায়। কথা বললেই লেখা হয়ে যায়, আর আপনার কণ্ঠ আপনার ম্যাকের বাইরে যায় না। অ্যাপটি বিনামূল্যে।

### हिन्दी

Loudpaper से मैक पर हिंदी वॉइस टाइपिंग की जा सकती है। बोलिए और लिखा जाएगा, और आपकी आवाज़ आपके मैक से बाहर नहीं जाती। ऐप मुफ़्त है।

## Good to know

- **Tell people you're taking notes.** In many places you need everyone's agreement to record a call.
- **Use headphones in calls.** Without them, short words from the other side can show up as yours.
- **Speaker names** come from Google Meet in Chrome or Arc, and from Slack, when they can be read. Everywhere else,
  WhatsApp and Safari included, you see Speaker 1, 2, 3. Click one to name it, and Loudpaper knows that voice next
  time. Keep Meet in a window of its own: names stop while another tab covers it.
- **Summaries can be wrong.** Check dates and who said what.
- **With your own Gemini key,** Google writes the summaries and answers Ask. It gets the words of your meetings, their
  titles, who was invited and the notes you type, when a meeting ends and when you ask. Never the sound. With a
  free key, Google may use them and people there may read them, so use a paid key for private meetings, and in the UK, EU
  and Switzerland, where Google asks for one. The key is kept in a file only your Mac account can read, and goes only to Google.
- **It goes online only** to download models, from GitHub and Hugging Face, and once a day to ask GitHub whether a new
  version is out, and download it. You can turn off either in Settings. A new version is only put in place if it's signed
  with Loudpaper's own key. If you connect an AI app such as Claude on the
  AI apps page, that app can read your meeting notes, and what it reads goes to its maker.

Meeting notes are plain text files on your Mac, in `~/Library/Application Support/Loudpaper/`.

## Something wrong, or an idea?

[Open an issue](https://github.com/shihabshaharia/loudpaper/issues). Anyone can read it, so leave out private parts of
your meetings.

## Building it, and the licence

All Rust. How it's built and what state each part is in is in [DEVELOPING.md](DEVELOPING.md). Free software under the
[GNU AGPL v3](LICENSE); what it's made with is in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
