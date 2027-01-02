// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The person's choices, kept as `key = value` lines so they can be read and fixed by hand.

use crate::{Language, hold::TalkKey, onboarding::Without, output::Outputs};

/// Out of the box, the wake word is the name of the app's helper.
pub const WAKE_WORD: &str = "Benji";

/// How long a meeting's sound may be kept, in days, as offered: never kept, a week, or the longest there is.
pub const AUDIO_DAYS: [u32; 3] = [0, 7, MOST_AUDIO_DAYS];
/// A meeting's sound is never kept longer than this: it has other people's voices in it.
pub const MOST_AUDIO_DAYS: u32 = 30;

/// How many minutes before a meeting it's offered to join and take notes, as offered: not at all, or 1 or 5.
pub const REMIND_MINUTES: [u32; 3] = [0, 1, 5];

/// Light or dark windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    /// Whichever the computer has.
    #[default]
    System,
    Light,
    Dark,
}

impl Look {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

/// An AI app of theirs that answers the questions asked in Loudpaper, with their own sign-in and plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OwnAi {
    Claude,
    Codex,
}

impl OwnAi {
    pub const ALL: [Self; 2] = [Self::Claude, Self::Codex];

    fn word(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }
}

/// The model that reads English.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum English {
    /// Cohere Transcribe 2.0 Nano, where it's on this computer; else Parakeet.
    #[default]
    Cohere,
    /// NVIDIA's Parakeet TDT 0.6B v2.
    Parakeet,
}

impl English {
    pub const ALL: [Self; 2] = [Self::Cohere, Self::Parakeet];

    fn word(self) -> &'static str {
        match self {
            Self::Cohere => "cohere",
            Self::Parakeet => "parakeet",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub setup_done: bool,
    /// What they finished setup without, by saying "Not now".
    pub without: Without,
    /// Listening for the wake word all the time. Off until turned on: the microphone stays open while it is.
    pub wake_word_on: bool,
    pub wake_word: String,
    /// Offering to take notes when a call begins.
    pub offer_notes: bool,
    /// Notes of a call stop by themselves when it ends.
    pub stop_with_call: bool,
    /// Short sounds when a dictation begins and ends, and when a summary is ready.
    pub sounds: bool,
    /// The small bar at the edge of the screen while notes are taken.
    pub show_bar: bool,
    /// What's coming up in their calendar, on Home. Offered there until they connect it or turn it down.
    pub show_calendar: bool,
    /// AI apps on this Mac, such as Claude, Codex or Cursor, may read their meetings: notes, summaries and transcripts,
    /// through `loudpaper-mcp`. Never change them. Off until turned on: what an AI reads goes to the company that runs it.
    pub ai_apps: bool,
    /// Setup has asked them whether to connect AI apps, whatever they said.
    pub ai_asked: bool,
    /// They set up an AI app that isn't among those Loudpaper connects.
    pub ai_other: bool,
    /// Which of their own AI apps answers what's asked in Loudpaper, instead of the model on this Mac. None until they
    /// choose one: the question and what's read for it go to the company that runs it.
    pub answers_by: Option<OwnAi>,
    /// The models those answer with, when they chose one.
    pub claude_model: Option<String>,
    pub codex_model: Option<String>,
    /// They closed the offer on Home to connect an AI app.
    pub ai_card_closed: bool,
    /// They closed the offer on Home to use their own Gemini key.
    pub gemini_card_closed: bool,
    /// Looking once a day whether a newer Loudpaper is out.
    pub look_for_updates: bool,
    /// Fetching it too, and putting it in place when Loudpaper restarts: [`Settings::updates_itself`].
    pub auto_update: bool,
    /// The new version they said "Not now" to: it isn't offered on Home again, a newer one is.
    pub not_now_to: Option<String>,
    /// Asking now and then how a dictation went.
    pub ask_feedback: bool,
    /// The day it may next ask, counted from 1970. None until it has asked once.
    pub feedback_after: Option<u64>,
    /// Whether meetings get a summary, which needs a model of 3.3 GB fetched for it. None until setup asks.
    pub summaries: Option<bool>,
    /// Summaries and Ask are by Gemini, with their own key, instead of the model on this Mac: what's said in their
    /// meetings goes to Google. Only once a key of theirs has worked.
    pub by_gemini: bool,
    /// One of their own AI apps writes the summaries, whoever `by_gemini` says: what's said in their meetings goes to
    /// the company that runs it. And since when, in seconds from 1970: what was said before isn't sent by itself.
    pub summaries_by: Option<OwnAi>,
    pub summaries_since: u64,
    /// Another Gemini model than the one Loudpaper picks, for when that one is gone. Only by hand, in the file.
    pub gemini_model: Option<String>,
    /// The key held to talk.
    pub talk_key: TalkKey,
    /// How many minutes before a meeting in their calendar it's offered to join it and take notes. 0 for never.
    pub remind_before: u32,
    /// Counting down to the next meeting beside the menu bar icon.
    pub count_down: bool,
    /// Who tidies a dictation's punctuation and grammar before it's typed.
    pub tidy: Tidy,
    /// What happens to other sound while they dictate, and how quiet it gets, in hundredths of what it was.
    pub other_sound: OtherSound,
    pub quiet_to: u32,
    /// Not in headphones, whose sound the microphone doesn't hear.
    pub not_in_headphones: bool,
    pub look: Look,
    /// How many more meetings' sound is kept on this computer as it was heard, to check how they're read. For testing,
    /// in builds for development only. None unless turned on.
    pub keep_meeting_audio: u32,
    /// For how many days each meeting's sound is kept, to listen to again: 0 for not at all, never more than
    /// [`MOST_AUDIO_DAYS`]. None until they've chosen, and nothing is kept until then.
    pub meeting_audio_days: Option<u32>,
    /// The languages they dictate in, in [`Language::ALL`]'s order, at least one. With more than one, each dictation is
    /// read in whichever of them it sounds like.
    languages: Vec<Language>,
    pub english: English,
    /// The microphone to use by name, or the Mac's default.
    pub microphone: Option<String>,
    /// Which letters Bangla and Hindi are typed in, everywhere and app by app.
    pub output: Outputs,
    /// Lines this version doesn't know, kept as they were for a newer one.
    unknown: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            setup_done: false,
            without: Without::default(),
            wake_word_on: false,
            wake_word: WAKE_WORD.into(),
            offer_notes: true,
            stop_with_call: true,
            sounds: true,
            show_bar: true,
            show_calendar: true,
            ai_apps: false,
            ai_asked: false,
            ai_other: false,
            answers_by: None,
            claude_model: None,
            codex_model: None,
            ai_card_closed: false,
            gemini_card_closed: false,
            look_for_updates: true,
            auto_update: true,
            not_now_to: None,
            ask_feedback: true,
            feedback_after: None,
            summaries: None,
            by_gemini: false,
            summaries_by: None,
            summaries_since: 0,
            gemini_model: None,
            talk_key: TalkKey::default(),
            remind_before: 1,
            count_down: true,
            tidy: Tidy::Off,
            other_sound: OtherSound::Leave,
            quiet_to: 20,
            not_in_headphones: false,
            look: Look::System,
            keep_meeting_audio: 0,
            meeting_audio_days: None,
            languages: vec![Language::English],
            english: English::default(),
            microphone: None,
            output: Outputs::default(),
            unknown: Vec::new(),
        }
    }
}

/// Who tidies what's dictated before it's typed: nobody, until they choose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tidy {
    #[default]
    Off,
    /// The model that writes summaries on this Mac.
    Mac,
    /// Gemini, with their own key: the words of each dictation go to Google. A choice of its own, as a key given for
    /// meetings says nothing about what they dictate.
    Gemini,
    /// Their own Claude, on their plan: the words of each dictation go to Anthropic. A choice of its own too.
    Claude,
}

impl Tidy {
    fn word(self) -> &'static str {
        match self {
            Self::Off => "no",
            Self::Mac => "yes",
            // a version from before this reads it as no
            Self::Gemini => "gemini",
            Self::Claude => "claude",
        }
    }
}

/// Other sound while they dictate, so the microphone hears them and little else.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OtherSound {
    /// As it is: the volume is theirs, until they ask for this.
    #[default]
    Leave,
    Quieter,
    Silent,
}

/// How quiet other sound may get, in hundredths of what it was, as offered.
pub const QUIET_TO: [u32; 4] = [10, 20, 35, 50];

impl OtherSound {
    pub const ALL: [Self; 3] = [Self::Leave, Self::Quieter, Self::Silent];

    fn word(self) -> &'static str {
        match self {
            Self::Leave => "leave",
            Self::Quieter => "quieter",
            Self::Silent => "silent",
        }
    }
}

fn yes(value: &str) -> bool {
    matches!(value, "yes" | "on" | "true" | "done")
}

impl Settings {
    /// The share of its volume other sound keeps while they dictate; None when it's left alone.
    pub fn quiet_share(&self) -> Option<f32> {
        match self.other_sound {
            OtherSound::Leave => None,
            OtherSound::Quieter => Some(self.quiet_to as f32 / 100.),
            OtherSound::Silent => Some(0.),
        }
    }

    /// Whether a new version is fetched and put in place without asking.
    pub fn updates_itself(&self) -> bool {
        self.look_for_updates && self.auto_update
    }

    /// Anything missing or unreadable keeps its default.
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=').map(|(k, v)| (k.trim(), v.trim())) else {
                if !line.trim().is_empty() {
                    settings.unknown.push(line.to_string());
                }
                continue;
            };
            match key {
                "setup" => settings.setup_done = yes(value),
                "set up without the microphone" => settings.without.microphone = yes(value),
                "set up without accessibility" => settings.without.pasting = yes(value),
                "wake word on" => settings.wake_word_on = yes(value),
                "offer notes for calls" => settings.offer_notes = yes(value),
                "stop notes when a call ends" => settings.stop_with_call = yes(value),
                "sounds" => settings.sounds = yes(value),
                "small bar during notes" => settings.show_bar = yes(value),
                "calendar on home" => settings.show_calendar = yes(value),
                "ai apps can read meetings" => settings.ai_apps = yes(value),
                "asked about ai apps" => settings.ai_asked = yes(value),
                "another ai app can read meetings" => settings.ai_other = yes(value),
                "questions answered by" => match OwnAi::ALL.into_iter().find(|ai| ai.word() == value) {
                    Some(ai) => settings.answers_by = Some(ai),
                    None => settings.unknown.push(line.to_string()),
                },
                "claude model" if !value.is_empty() => settings.claude_model = Some(value.to_string()),
                "codex model" if !value.is_empty() => settings.codex_model = Some(value.to_string()),
                "ai apps offer on home closed" => settings.ai_card_closed = yes(value),
                "gemini offer on home closed" => settings.gemini_card_closed = yes(value),
                "look for new versions" => settings.look_for_updates = yes(value),
                "update by itself" => settings.auto_update = yes(value),
                "not now to version" if !value.is_empty() => settings.not_now_to = Some(value.to_string()),
                "ask how dictations went" => settings.ask_feedback = yes(value),
                "next day to ask" => settings.feedback_after = value.parse().ok(),
                "write meeting summaries" => settings.summaries = Some(yes(value)),
                "summaries by" => settings.by_gemini = value == "gemini",
                "summaries written by" => match OwnAi::ALL.into_iter().find(|ai| ai.word() == value) {
                    Some(ai) => settings.summaries_by = Some(ai),
                    None => settings.unknown.push(line.to_string()),
                },
                "summaries written there since" => settings.summaries_since = value.parse().unwrap_or(0),
                "gemini model" if !value.is_empty() => settings.gemini_model = Some(value.to_string()),
                "hold to talk" => settings.talk_key = TalkKey::from_word(value).unwrap_or_default(),
                "minutes to remind before meetings" => {
                    settings.remind_before = value.parse::<u32>().unwrap_or(1).min(60)
                }
                "count down to meetings" => settings.count_down = yes(value),
                "tidy dictations" => {
                    settings.tidy = match value {
                        "gemini" => Tidy::Gemini,
                        "claude" => Tidy::Claude,
                        _ if yes(value) => Tidy::Mac,
                        _ => Tidy::Off,
                    }
                }
                "other sound while dictating" => match OtherSound::ALL.into_iter().find(|does| does.word() == value) {
                    Some(does) => settings.other_sound = does,
                    None => settings.unknown.push(line.to_string()),
                },
                "how quiet other sound gets" => settings.quiet_to = value.parse::<u32>().unwrap_or(20).min(90),
                "leave sound in headphones" => settings.not_in_headphones = yes(value),
                "english is read by" => match English::ALL.into_iter().find(|model| model.word() == value) {
                    Some(model) => settings.english = model,
                    None => settings.unknown.push(line.to_string()),
                },
                "look" => match Look::ALL.into_iter().find(|look| look.name() == value) {
                    Some(look) => settings.look = look,
                    None => settings.unknown.push(line.to_string()),
                },
                "keep audio of meetings" => settings.keep_meeting_audio = value.parse().unwrap_or(0),
                "days to keep the sound of meetings" => {
                    settings.meeting_audio_days = value.parse::<u32>().ok().map(|days| days.min(MOST_AUDIO_DAYS));
                }
                // the one it came with, under the name before
                "wake word" if value == "Hey Sayvis" => {}
                "wake word" if !value.is_empty() => settings.wake_word = value.to_string(),
                "language" => match languages(value) {
                    Some(languages) => settings.set_languages(&languages),
                    None => settings.unknown.push(line.to_string()),
                },
                "microphone" if !value.is_empty() => settings.microphone = Some(value.to_string()),
                _ if settings.output.read_line(key, value) => {}
                _ => settings.unknown.push(line.to_string()),
            }
        }
        settings
    }

    /// The model one of theirs answers with; None for the one it takes unless told otherwise.
    pub fn model_of(&mut self, ai: OwnAi) -> &mut Option<String> {
        match ai {
            OwnAi::Claude => &mut self.claude_model,
            OwnAi::Codex => &mut self.codex_model,
        }
    }

    /// Whether the model on this Mac has work: summaries nobody else writes, or dictations tidied here.
    pub fn needs_model(&self) -> bool {
        self.summaries == Some(true) && !self.by_gemini && self.summaries_by.is_none() || self.tidy == Tidy::Mac
    }

    /// The first of the languages: the one dictations are read in when only one is chosen.
    pub fn language(&self) -> Language {
        self.languages[0]
    }

    /// Whether they've had their say on what's fetched: setup asks their languages, then about summaries. A language
    /// chosen in Settings before that counts too.
    pub fn may_fetch(&self) -> bool {
        self.summaries.is_some() || self.languages != [Language::English]
    }

    pub fn languages(&self) -> &[Language] {
        &self.languages
    }

    /// Put in [`Language::ALL`]'s order, each once. An empty choice keeps the languages there were.
    pub fn set_languages(&mut self, chosen: &[Language]) {
        let languages: Vec<Language> = Language::ALL.into_iter().filter(|l| chosen.contains(l)).collect();
        if !languages.is_empty() {
            self.languages = languages;
        }
    }

    pub fn to_text(&self) -> String {
        let on = |b: bool| if b { "yes" } else { "no" };
        let language = self.languages.iter().map(|l| name(*l)).collect::<Vec<_>>().join(", ");
        let mut lines = vec![
            format!("setup = {}", if self.setup_done { "done" } else { "no" }),
            format!("set up without the microphone = {}", on(self.without.microphone)),
            format!("set up without accessibility = {}", on(self.without.pasting)),
            format!("wake word on = {}", on(self.wake_word_on)),
            format!("wake word = {}", self.wake_word),
            format!("offer notes for calls = {}", on(self.offer_notes)),
            format!("stop notes when a call ends = {}", on(self.stop_with_call)),
            format!("sounds = {}", on(self.sounds)),
            format!("small bar during notes = {}", on(self.show_bar)),
            format!("calendar on home = {}", on(self.show_calendar)),
            format!("ai apps can read meetings = {}", on(self.ai_apps)),
            format!("asked about ai apps = {}", on(self.ai_asked)),
            format!("another ai app can read meetings = {}", on(self.ai_other)),
            format!("ai apps offer on home closed = {}", on(self.ai_card_closed)),
            format!("gemini offer on home closed = {}", on(self.gemini_card_closed)),
            format!("look for new versions = {}", on(self.look_for_updates)),
            format!("update by itself = {}", on(self.auto_update)),
            format!("ask how dictations went = {}", on(self.ask_feedback)),
            format!("minutes to remind before meetings = {}", self.remind_before),
            format!("count down to meetings = {}", on(self.count_down)),
            format!("tidy dictations = {}", self.tidy.word()),
            format!("other sound while dictating = {}", self.other_sound.word()),
            format!("how quiet other sound gets = {}", self.quiet_to),
            format!("leave sound in headphones = {}", on(self.not_in_headphones)),
            format!("look = {}", self.look.name()),
            format!("hold to talk = {}", self.talk_key.word()),
            format!("keep audio of meetings = {}", self.keep_meeting_audio),
            format!("language = {language}"),
            format!("english is read by = {}", self.english.word()),
        ];
        lines.extend(self.meeting_audio_days.map(|days| format!("days to keep the sound of meetings = {days}")));
        lines.extend(self.summaries.map(|yes| format!("write meeting summaries = {}", on(yes))));
        lines.extend(self.by_gemini.then(|| "summaries by = gemini".to_string()));
        lines.extend(self.summaries_by.map(|ai| format!("summaries written by = {}", ai.word())));
        lines.extend(self.summaries_by.map(|_| format!("summaries written there since = {}", self.summaries_since)));
        lines.extend(self.answers_by.map(|ai| format!("questions answered by = {}", ai.word())));
        lines.extend(self.claude_model.as_ref().map(|model| format!("claude model = {model}")));
        lines.extend(self.codex_model.as_ref().map(|model| format!("codex model = {model}")));
        lines.extend(self.gemini_model.as_ref().map(|model| format!("gemini model = {model}")));
        lines.extend(self.not_now_to.as_ref().map(|version| format!("not now to version = {version}")));
        lines.extend(self.feedback_after.map(|day| format!("next day to ask = {day}")));
        lines.extend(self.microphone.as_ref().map(|name| format!("microphone = {name}")));
        lines.extend(self.output.lines());
        // first, so what this version writes after them is what's read: a line kept from a later version, about
        // something chosen here since, mustn't win over the new choice
        let mut all = self.unknown.clone();
        all.extend(lines);
        all.join("\n") + "\n"
    }
}

fn name(language: Language) -> &'static str {
    match language {
        Language::English => "english",
        Language::Bangla => "bangla",
        Language::Hindi => "hindi",
    }
}

/// "english, bangla", or "auto" as the first version with two languages wrote English and Bangla.
fn languages(value: &str) -> Option<Vec<Language>> {
    if value == "auto" {
        return Some(vec![Language::English, Language::Bangla]);
    }
    value
        .split(',')
        .map(|word| Language::ALL.into_iter().find(|l| name(*l) == word.trim()))
        .collect::<Option<Vec<_>>>()
        .filter(|languages| !languages.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_install_has_the_defaults() {
        let settings = Settings::parse("");
        assert_eq!(settings, Settings::default());
        assert_eq!(settings.wake_word, "Benji");
        assert!(!settings.wake_word_on, "the microphone isn't opened without asking");
        assert_eq!(settings.keep_meeting_audio, 0, "nor is anyone's sound kept");
        assert_eq!(settings.meeting_audio_days, None, "until they choose");
        assert!(settings.stop_with_call && settings.show_bar, "as before they could be turned off");
        assert!(settings.show_calendar, "offered; macOS asks before any of it is read");
        assert_eq!(settings.remind_before, 1, "a minute before a meeting");
        assert_eq!(settings.quiet_share(), None, "the volume is theirs");
        assert!(!settings.ai_apps, "no AI reads a meeting until they let it");
        assert_eq!(settings.answers_by, None, "nor answers here");
        let claude = Settings { answers_by: Some(OwnAi::Claude), ..Settings::default() };
        assert_eq!(Settings::parse(&claude.to_text()), claude);
        let writes = Settings { summaries_by: Some(OwnAi::Codex), summaries_since: 12, ..Settings::default() };
        assert_eq!(Settings::parse(&writes.to_text()), writes);
        assert!(!settings.ai_asked && !settings.ai_card_closed, "and they're offered it");
    }

    #[test]
    fn what_is_saved_reads_back_the_same() {
        let mut settings = Settings {
            setup_done: true,
            without: Without { microphone: true, pasting: true },
            wake_word_on: true,
            wake_word: "Hey Loudpaper".into(),
            offer_notes: false,
            stop_with_call: false,
            sounds: false,
            show_bar: false,
            show_calendar: false,
            ai_apps: true,
            ai_asked: true,
            ai_other: true,
            answers_by: Some(OwnAi::Codex),
            claude_model: Some("opus".into()),
            codex_model: Some("gpt-9".into()),
            ai_card_closed: true,
            gemini_card_closed: true,
            look_for_updates: false,
            auto_update: false,
            not_now_to: Some("0.2.0".into()),
            ask_feedback: false,
            feedback_after: Some(20_450),
            summaries: Some(false),
            by_gemini: true,
            summaries_by: Some(OwnAi::Claude),
            summaries_since: 1_798_000_000,
            gemini_model: Some("gemini-9".into()),
            talk_key: TalkKey::RightCommand,
            remind_before: 5,
            count_down: false,
            other_sound: OtherSound::Quieter,
            quiet_to: 35,
            not_in_headphones: true,
            tidy: Tidy::Gemini,
            look: Look::Dark,
            keep_meeting_audio: 7,
            meeting_audio_days: Some(7),
            languages: vec![Language::Bangla],
            english: English::Parakeet,
            microphone: Some("MacBook Pro Microphone".into()),
            output: Outputs::default(),
            unknown: Vec::new(),
        };
        settings.output.add_app("Adobe Illustrator 2026");
        settings.output.apps[0].bangla = crate::output::Format::Bijoy;
        assert_eq!(Settings::parse(&settings.to_text()), settings);
        settings.set_languages(&[Language::Hindi, Language::English, Language::Hindi]);
        assert_eq!(settings.languages(), [Language::English, Language::Hindi], "in order, each once");
        assert!(settings.to_text().contains("language = english, hindi"));
        assert_eq!(Settings::parse(&settings.to_text()), settings);
        settings.set_languages(&[]);
        assert_eq!(settings.languages(), [Language::English, Language::Hindi], "never none");
    }

    #[test]
    fn a_meetings_sound_is_never_kept_longer_than_a_month() {
        assert_eq!(Settings::parse("days to keep the sound of meetings = 365").meeting_audio_days, Some(30));
        assert_eq!(Settings::parse("days to keep the sound of meetings = 0").meeting_audio_days, Some(0));
        assert_eq!(Settings::parse("days to keep the sound of meetings = soon").meeting_audio_days, None);
        assert!(AUDIO_DAYS.iter().all(|days| *days <= MOST_AUDIO_DAYS));
    }

    #[test]
    fn earlier_language_lines_still_read() {
        assert_eq!(Settings::parse("language = bangla").languages(), [Language::Bangla]);
        assert_eq!(Settings::parse("language = auto").languages(), [Language::English, Language::Bangla]);
        assert_eq!(Settings::parse("language = hindi,bangla").language(), Language::Bangla);
        let odd = Settings::parse("language = klingon, english");
        assert_eq!(odd.languages(), [Language::English]);
        assert!(odd.to_text().contains("klingon"), "kept for a newer version");
        let odd = Settings::parse("look = sepia");
        assert_eq!(odd.look, Look::System);
        assert!(odd.to_text().contains("look = sepia"));
    }

    #[test]
    fn the_old_file_and_unknown_lines_still_work() {
        assert!(Settings::parse("setup = done\n").setup_done, "written by the first version");
        let text = "theme = dark\nwake word =\n";
        let settings = Settings::parse(text);
        assert_eq!(settings.wake_word, "Benji", "an empty wake word keeps the default");
        assert!(settings.to_text().contains("theme = dark"), "kept for a newer version");
        // a language this version doesn't know, from a newer one, then a choice made here: the choice stays
        let mut settings = Settings::parse("language = english, urdu\n");
        settings.set_languages(&[Language::Bangla]);
        assert_eq!(Settings::parse(&settings.to_text()).languages(), [Language::Bangla]);
    }

    #[test]
    fn nothing_is_fetched_before_they_have_been_asked() {
        let mut settings = Settings::default();
        assert!(!settings.may_fetch(), "a new Mac");
        settings.set_languages(&[Language::Bangla]);
        assert!(settings.may_fetch());
        let settings = Settings { summaries: Some(false), ..Settings::default() };
        assert!(settings.may_fetch(), "asked, and it's English only");
    }

    #[test]
    fn someone_set_up_keeps_the_key_they_talk_with() {
        let key = |line: &str| Settings::parse(&format!("setup = done\n{line}")).talk_key;
        // on Windows "fn" is the right Ctrl, and "right command" F9, which aren't suggested there any more
        assert_eq!(key("hold to talk = fn"), TalkKey::Fn);
        assert_eq!(key("hold to talk = right command"), TalkKey::RightCommand);
        for unreadable in ["", "hold to talk = ", "hold to talk = the big one"] {
            assert_eq!(key(unreadable), TalkKey::default(), "{unreadable}");
        }
        for key in TalkKey::suggested(true, false) {
            let settings = Settings { talk_key: key, ..Settings::default() };
            assert_eq!(Settings::parse(&settings.to_text()).talk_key, key);
        }
    }
}
