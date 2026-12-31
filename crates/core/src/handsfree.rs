// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Hands-free mode: off, waiting for the wake word, or awake just after it.

use crate::{
    Language, Millis,
    clean::clean_spoken,
    lang::match_key,
    router::{AppCatalog, Command, Heard, Route, request, request_by_name, route},
    words::{Word, spell_words},
};

/// Awake this long after the wake word or the last command, then back to waiting.
pub const AWAKE_MS: Millis = 8_000;
/// A dictation goes on past a pause this short: the silence filter ends a sentence at half a second.
pub const FOLLOW_ON_MS: Millis = 2_000;
/// A dictation carries on for this long at most after the sentence that began it, however short the pauses.
pub const LONGEST_DICTATION_MS: Millis = 60_000;
/// Two taps of the modifier key this close turn hands-free on or off.
pub const DOUBLE_TAP_MS: Millis = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    Waiting,
    /// Just after the wake word on its own: the next sentence is the request.
    Awake {
        until: Millis,
    },
    /// Just after a command: another command counts, but nothing is typed without the wake word.
    Commands {
        until: Millis,
    },
    /// Just typed something: a sentence that starts before `until` carries on from it.
    Dictating {
        until: Millis,
    },
}

#[derive(Debug)]
pub struct HandsFree {
    wake_word: String,
    languages: Vec<Language>,
    /// The person's own words, spelled their way.
    words: Vec<Word>,
    state: State,
    /// When the dictation being typed began.
    dictation_began: Millis,
    /// Only what's said with the wake word counts: in a meeting, others may say "send it" too.
    only_by_name: bool,
}

impl HandsFree {
    /// While a meeting goes on, only what's said with the wake word counts: "send it" or "type …" said in the call,
    /// maybe by someone else, does nothing.
    pub fn only_by_name(&mut self, on: bool) {
        self.only_by_name = on;
    }

    /// The app has no name yet, so the wake word comes from settings. `None` when it has no words in it.
    pub fn new(wake_word: &str, languages: Vec<Language>, words: Vec<Word>) -> Option<Self> {
        let wake_word = match_key(wake_word);
        (!wake_word.is_empty()).then_some(Self {
            wake_word,
            languages,
            words,
            state: State::Off,
            dictation_began: 0,
            only_by_name: false,
        })
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn toggle(&mut self) {
        self.state = if self.state == State::Off { State::Waiting } else { State::Off };
    }

    /// Back to waiting for the wake word, as when a dictation takes the microphone: what was said before it is over.
    pub fn wait(&mut self) {
        if self.state != State::Off {
            self.state = State::Waiting;
        }
    }

    /// The keyword spotter heard the wake word.
    pub fn wake(&mut self, now: Millis) {
        if self.state != State::Off {
            self.state = State::Awake { until: now + AWAKE_MS };
        }
    }

    /// Back to waiting if the last window has closed by `now`. Not needed before [`heard`](Self::heard), which goes by
    /// when each sentence started; and never with the clock while sentences are still being read, or it closes a window
    /// they began in.
    pub fn tick(&mut self, now: Millis) {
        let ends = |until: Millis| now >= until;
        if matches!(self.state, State::Awake { until } | State::Commands { until } | State::Dictating { until } if ends(until))
        {
            self.state = State::Waiting;
        }
    }

    /// A finished sentence, which started at `started`: what to type and do, if it was meant for the app.
    ///
    /// Waiting, only `type …`, `send it` and `open [app]` count, or a sentence that starts with the wake word. After the
    /// wake word, the rest is a dictation: commands are done, and anything else is typed. A command keeps it awake for
    /// the next one. Typing carries on through short pauses, then goes back to waiting. `now` is when the sentence
    /// ended.
    pub fn heard(&mut self, text: &str, started: Millis, now: Millis, apps: &AppCatalog) -> Option<Reply> {
        let named = starts_with_wake_word(text, &self.wake_word);
        // the wake word again starts a new request, not more of the last one
        let carries_on = matches!(self.state, State::Dictating { until } if started < until) && named.is_none();
        let only_commands = matches!(self.state, State::Commands { until } if started < until) && named.is_none();
        // said with its name, or just after the name alone: a request made of the computer, which may be asked nicely
        let by_name = named.is_some() || matches!(self.state, State::Awake { until } if started < until);
        let (heard, said) = match self.state {
            State::Off => return None,
            // a long one still counts as awake if it began in time
            State::Awake { until } | State::Commands { until } | State::Dictating { until } if started < until => {
                (Heard::Awake, named.unwrap_or(text))
            }
            _ => match starts_with_wake_word(text, &self.wake_word) {
                Some(rest) => (Heard::Awake, rest),
                None => (Heard::Waiting, text),
            },
        };
        let clean = |text: &str| spell_words(&clean_spoken(text, Language::English), &self.words);
        let mut reply = match heard {
            Heard::Awake if match_key(said).is_empty() => {
                // only the wake word: the request comes next
                self.state = State::Awake { until: now + AWAKE_MS };
                return None;
            }
            Heard::Awake => {
                let (text, then) = if by_name {
                    request_by_name(&clean(said), &self.languages, apps)
                } else {
                    request(&clean(said), &self.languages, apps, true)
                };
                if only_commands && !text.is_empty() {
                    // after a command only another command, or what counts without the wake word ("type …")
                    match route(said, Heard::Waiting, &self.languages, apps) {
                        Route::Type(text) => Reply { text: clean(&text), then: None },
                        _ => return None,
                    }
                } else {
                    Reply { text, then }
                }
            }
            _ if self.only_by_name => return None,
            _ => match route(said, Heard::Waiting, &self.languages, apps) {
                Route::SendIt => Reply { text: String::new(), then: Some(Command::Send) },
                Route::OpenApp(app) => Reply { text: String::new(), then: Some(Command::Open(app)) },
                Route::Type(text) => Reply { text: clean(&text), then: None },
                _ => return None,
            },
        };
        if reply.text.is_empty() && reply.then.is_none() {
            return None;
        }
        // a message sent or an app opened ends the dictation: what's said next isn't more of it
        let ends = matches!(reply.then, Some(Command::Send | Command::Open(_)));
        self.state = if !reply.text.is_empty() && !ends {
            if !carries_on {
                self.dictation_began = started;
            }
            State::Dictating { until: (now + FOLLOW_ON_MS).min(self.dictation_began + LONGEST_DICTATION_MS) }
        } else if heard == Heard::Awake && !matches!(reply.then, Some(Command::Notes { .. })) {
            // not after starting or stopping notes: the meeting's talk isn't for the app
            State::Commands { until: now + AWAKE_MS }
        } else {
            State::Waiting
        };
        // a space between it and what was typed just before
        if carries_on && !reply.text.is_empty() {
            reply.text.insert(0, ' ');
        }
        Some(reply)
    }
}

/// What a sentence heard hands-free asks for: text to type, then a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub then: Option<Command>,
}

/// Words said before a name to call it, which may come before the wake word.
const GREETINGS: &[&str] = &["hey", "hi", "okay", "ok", "oh", "yo", "hello"];

/// In a word: a letter or digit, or a mark that joins or changes Hindi and Bangla letters.
pub fn in_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\u{93c}' | '\u{94d}' | '\u{9bc}' | '\u{9cd}' | '\u{200c}' | '\u{200d}')
}

/// How a word sounds, roughly, so the speech model's spellings of a name match: Benji, Benjy, Bengie, Benjee.
fn sound(word: &str) -> String {
    let letters: String = word.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    let mut key = String::new();
    let chars: Vec<char> = letters.chars().collect();
    for (n, &c) in chars.iter().enumerate() {
        let next = chars.get(n + 1).copied();
        let c = match c {
            // a soft g sounds like j
            'g' if matches!(next, Some('i' | 'e' | 'y')) => 'j',
            'y' | 'e' if n > 0 && next.is_none() => 'i',
            c => c,
        };
        key.push(c);
    }
    // ie, ee, and doubled letters say one sound
    let key = key.replace("ie", "i").replace("ee", "i").replace("ei", "i");
    let mut out = String::new();
    for c in key.chars() {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// What follows the wake word, if `text` starts with it, perhaps after "hey" or "okay". Elsewhere in a sentence it
/// doesn't count: "I told Benji about it" isn't a request. Empty when nothing followed yet.
pub fn starts_with_wake_word<'a>(text: &'a str, wake_word: &str) -> Option<&'a str> {
    let wanted = sound(&wake_word.split_whitespace().collect::<String>());
    if wanted.is_empty() {
        return None;
    }
    // each word and where it ends
    let mut words = Vec::new();
    let mut start = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        let in_word = in_word(c) || c == '\'';
        match (start, in_word) {
            (None, true) => start = Some(at),
            (Some(from), false) => {
                words.push((&text[from..at], at));
                start = None;
            }
            _ => {}
        }
    }
    let greeted = words.first().is_some_and(|(w, _)| GREETINGS.contains(&w.to_lowercase().as_str()));
    let parts = wake_word.split_whitespace().count();
    // the name as one word, or heard in pieces ("Ben G"); after a greeting, or with one in it ("Hey Loudpaper")
    let tries = (0..=usize::from(greeted)).flat_map(|skip| (parts..=parts + 1).map(move |take| (skip, take)));
    for (skip, take) in tries {
        let Some(said) = words.get(skip..skip + take) else { continue };
        // a letter said alone is its name: "Ben G" is Benji
        let letter = |w: &str| match w.to_lowercase().as_str() {
            "g" => "ji".to_string(),
            "j" => "jay".to_string(),
            "b" | "c" | "d" | "p" | "t" | "v" | "z" => format!("{}i", w.to_lowercase()),
            _ => w.to_string(),
        };
        if sound(&said.iter().map(|(w, _)| letter(w)).collect::<String>()) == wanted {
            let end = said.last().map_or(0, |(_, end)| *end);
            return Some(text[end..].trim_start_matches(|c: char| !c.is_alphanumeric()));
        }
    }
    None
}

/// Spots a double tap of a modifier key used on its own.
#[derive(Debug, Default)]
pub struct DoubleTap {
    last: Option<Millis>,
}

impl DoubleTap {
    /// The key went down and up with nothing else pressed. True on the second of two quick taps.
    pub fn tap(&mut self, now: Millis) -> bool {
        let double = self.last.is_some_and(|last| now.saturating_sub(last) <= DOUBLE_TAP_MS);
        self.last = if double { None } else { Some(now) };
        double
    }

    /// Any other key: Cmd+C then Cmd+V is not a double tap.
    pub fn other_key(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::{Action, Chord, Edit, Key};
    use crate::words::parse_words;

    #[test]
    fn the_wake_word_starts_a_request() {
        fn rest(text: &str) -> Option<&str> {
            starts_with_wake_word(text, "Benji")
        }
        assert_eq!(rest("Benji, send it."), Some("send it."));
        assert_eq!(rest("Hey Benjy. Open Slack."), Some("Open Slack."));
        assert_eq!(rest("Okay Bengie, undo that."), Some("undo that."));
        assert_eq!(rest("Hey Ben G, new line."), Some("new line."), "heard in two pieces");
        assert_eq!(rest("Benji."), Some(""), "the command may come next");
    }

    #[test]
    fn a_wake_word_in_hindi_or_bangla_letters() {
        assert_eq!(starts_with_wake_word("क्षमा, send it", "क्षमा"), Some("send it"));
        assert_eq!(starts_with_wake_word("বন্ধু send it", "বন্ধু"), Some("send it"));
        assert_eq!(starts_with_wake_word("मित्रत्व, send it", "मित्रत्व"), Some("send it"));
    }

    #[test]
    fn the_wake_word_elsewhere_is_just_talk() {
        for text in
            ["I told Benji about it.", "Benjamin is coming over.", "Hey Ben, how are you?", "Bend your knees.", ""]
        {
            assert_eq!(starts_with_wake_word(text, "Benji"), None, "{text}");
        }
        assert_eq!(
            starts_with_wake_word("Hey Loudpaper, send it", "hey loudpaper"),
            Some("send it"),
            "hey in the name"
        );
        assert_eq!(starts_with_wake_word("Hey Loudpaper, send it", "Loudpaper"), Some("send it"));
        assert_eq!(
            starts_with_wake_word("Hey loud paper, send it", "Hey Loudpaper"),
            Some("send it"),
            "as it is heard"
        );
    }

    fn on() -> (HandsFree, AppCatalog) {
        let mut h =
            HandsFree::new("Hey Computer", Language::ALL.to_vec(), parse_words("Frigade")).expect("a wake word");
        h.toggle();
        (h, AppCatalog::new(["Slack".to_string()]))
    }

    #[test]
    fn needs_a_wake_word() {
        assert!(HandsFree::new(" . ", vec![Language::English], vec![]).is_none());
    }

    fn typed(text: &str) -> Option<Reply> {
        Some(Reply { text: text.into(), then: None })
    }
    fn done(command: Command) -> Option<Reply> {
        Some(Reply { text: String::new(), then: Some(command) })
    }

    #[test]
    fn off_hears_nothing() {
        let (mut h, apps) = on();
        h.toggle();
        h.wake(0);
        assert_eq!(h.state(), State::Off);
        assert_eq!(h.heard("Hey computer, send it", 0, 500, &apps), None);
    }

    #[test]
    fn waiting_only_three_commands_count() {
        let (mut h, apps) = on();
        assert_eq!(h.heard("Send it.", 0, 500, &apps), done(Command::Send));
        assert_eq!(h.heard("Open Slack.", 600, 900, &apps), done(Command::Open("Slack".into())));
        assert_eq!(h.heard("New line.", 1_000, 1_500, &apps), None, "editing needs the wake word");
        assert_eq!(h.heard("I'll send it tomorrow, and open the window.", 2_000, 3_000, &apps), None);
        assert_eq!(h.state(), State::Waiting);
    }

    #[test]
    fn the_wake_word_then_a_dictation_then_back_to_waiting() {
        let (mut h, apps) = on();
        assert_eq!(
            h.heard("Hey computer, tell the frigade team I'm late.", 0, 2_000, &apps),
            typed("tell the Frigade team I'm late.")
        );
        assert_eq!(h.state(), State::Dictating { until: 2_000 + FOLLOW_ON_MS });
        h.tick(2_000 + FOLLOW_ON_MS);
        assert_eq!(h.state(), State::Waiting, "a longer pause ends it");
        let sent = h.heard("Hey computer, see you at six. Send it.", 6_000, 8_000, &apps);
        assert_eq!(sent, Some(Reply { text: "see you at six.".into(), then: Some(Command::Send) }));
    }

    #[test]
    fn the_wake_word_alone_waits_for_the_request() {
        let (mut h, apps) = on();
        assert_eq!(h.heard("Hey, computer.", 0, 800, &apps), None);
        assert_eq!(h.state(), State::Awake { until: 800 + AWAKE_MS });
        assert_eq!(h.heard("Make it shorter, please.", 1_000, 2_000, &apps), typed("Make it shorter, please."));
        assert_eq!(h.heard("New line.", 4_500, 5_000, &apps), None, "back to waiting after typing");
    }

    #[test]
    fn in_a_meeting_only_what_is_said_with_the_wake_word_counts() {
        let (mut h, apps) = on();
        h.only_by_name(true);
        assert_eq!(h.heard("Send it.", 0, 1_000, &apps), None, "said in the call");
        assert_eq!(h.heard("Type in the code.", 2_000, 3_000, &apps), None);
        assert_eq!(
            h.heard("Hey computer, send it.", 4_000, 5_000, &apps),
            Some(Reply { text: String::new(), then: Some(Command::Send) })
        );
        h.only_by_name(false);
        assert_eq!(
            h.heard("Open Slack.", 20_000, 21_000, &apps),
            Some(Reply { text: String::new(), then: Some(Command::Open("Slack".into())) })
        );
    }

    #[test]
    fn only_a_request_made_by_name_may_be_asked_nicely() {
        let (mut h, apps) = on();
        let did = |action| Some(Reply { text: String::new(), then: Some(Command::Do(action)) });
        assert_eq!(h.heard("Hey computer, close this tab, please.", 0, 1_000, &apps), did(Action::CloseTab));
        // just after a command, said to someone else: nothing done
        assert_eq!(h.heard("Could you start over?", 1_500, 2_500, &apps), None);
        assert_eq!(h.heard("Hey computer.", 3_000, 3_500, &apps), None);
        assert_eq!(h.heard("Can you scroll down a bit?", 4_000, 5_000, &apps), did(Action::ScrollDown));
    }

    #[test]
    fn a_dictation_in_between_ends_the_wait_for_a_request() {
        let (mut h, apps) = on();
        assert_eq!(h.heard("Hey computer.", 0, 800, &apps), None);
        // the person holds Fn and dictates instead; the wake word's clock stood still meanwhile
        h.wait();
        assert_eq!(h.heard("That was a long one.", 1_000, 2_000, &apps), None, "not typed");
        let mut off = HandsFree::new("Benji", Language::ALL.to_vec(), Vec::new()).unwrap();
        off.wait();
        assert_eq!(off.state(), State::Off);
    }

    #[test]
    fn a_dictation_read_late_still_carries_on() {
        // the next sentence is only read a while after it ends: what counts is when it started
        let (mut h, apps) = on();
        assert_eq!(h.heard("Hey computer, the build is green.", 0, 2_000, &apps), typed("the build is green."));
        assert_eq!(h.heard("Ship it after lunch.", 3_500, 6_000, &apps), typed(" Ship it after lunch."));
    }

    #[test]
    fn a_dictation_carries_on_for_a_minute_at_most() {
        let (mut h, apps) = on();
        assert_eq!(h.heard("Hey computer, one.", 0, 1_000, &apps), typed("one."));
        let mut at = 1_500;
        while at < LONGEST_DICTATION_MS {
            assert!(h.heard("And more.", at, at + 1_000, &apps).is_some(), "still going at {at}");
            at += 1_500;
        }
        assert_eq!(h.heard("And more.", at, at + 1_000, &apps), None, "a minute on, it needs the wake word again");
    }

    #[test]
    fn a_dictation_carries_on_past_a_short_pause() {
        let (mut h, apps) = on();
        assert_eq!(h.heard("Hey computer, the build is green.", 0, 2_000, &apps), typed("the build is green."));
        assert_eq!(h.heard("I'll ship it after lunch.", 3_000, 4_500, &apps), typed(" I'll ship it after lunch."));
        let sent = h.heard("Send it.", 5_500, 6_000, &apps);
        assert_eq!(sent, Some(Reply { text: String::new(), then: Some(Command::Send) }), "commands count too");
        assert_eq!(h.state(), State::Commands { until: 6_000 + AWAKE_MS });
        assert_eq!(h.heard("Thanks.", 7_000, 7_500, &apps), None, "nothing typed after a command");
    }

    #[test]
    fn nothing_is_typed_after_a_dictation_that_was_sent() {
        let (mut h, apps) = on();
        let sent = h.heard("Hey computer, see you at six. Send it.", 0, 2_000, &apps);
        assert_eq!(sent, Some(Reply { text: "see you at six.".into(), then: Some(Command::Send) }));
        assert_eq!(h.heard("Thanks so much.", 2_500, 3_500, &apps), None);
    }

    #[test]
    fn the_wake_word_during_a_dictation_starts_a_new_one() {
        let (mut h, apps) = on();
        assert_eq!(h.heard("Hey computer, the build is green.", 0, 2_000, &apps), typed("the build is green."));
        assert_eq!(h.heard("Hey computer, new message.", 2_500, 3_500, &apps), typed("new message."));
        // the minute counts from the new one
        assert_eq!(h.state(), State::Dictating { until: 3_500 + FOLLOW_ON_MS });
    }

    #[test]
    fn type_still_works_right_after_a_command() {
        let (mut h, apps) = on();
        assert_eq!(h.heard("Hey computer, select all.", 0, 900, &apps), done(Command::Edit(Edit::SelectAll)));
        assert_eq!(h.heard("Type hello there.", 1_500, 2_500, &apps), typed("hello there."));
    }

    #[test]
    fn commands_keep_it_awake_for_the_next() {
        let (mut h, apps) = on();
        assert_eq!(h.heard("Hey computer, select all.", 0, 900, &apps), done(Command::Edit(Edit::SelectAll)));
        assert_eq!(h.state(), State::Commands { until: 900 + AWAKE_MS });
        assert_eq!(h.heard("Nice one.", 1_000, 1_400, &apps), None, "only commands, until the wake word again");
        assert_eq!(h.heard("Copy.", 1_500, 1_900, &apps), done(Command::Edit(Edit::Copy)));
        h.tick(1_900 + AWAKE_MS);
        assert_eq!(h.state(), State::Waiting);
        assert_eq!(h.heard("Paste.", 20_000, 20_500, &apps), None);
    }

    #[test]
    fn the_meetings_talk_is_not_taken_for_commands_after_starting_notes() {
        let (mut h, apps) = on();
        assert_eq!(h.heard("Hey computer, start notes.", 0, 900, &apps), done(Command::Notes { start: true }));
        assert_eq!(h.state(), State::Waiting);
        assert_eq!(h.heard("Pause.", 1_500, 1_900, &apps), None, "someone in the meeting");
        assert_eq!(h.heard("Hey computer, stop notes.", 30_000, 30_900, &apps), done(Command::Notes { start: false }));
        assert_eq!(h.heard("Close the tab.", 31_500, 31_900, &apps), None, "the Meetings window may be in front");
    }

    #[test]
    fn tabs_sound_and_notes_after_the_wake_word() {
        let (mut h, apps) = on();
        assert_eq!(h.heard("Hey computer, open a new tab.", 0, 900, &apps), done(Command::Do(Action::NewTab)));
        assert_eq!(h.state(), State::Commands { until: 900 + AWAKE_MS });
        // one after another, without the wake word again
        assert_eq!(h.heard("Next tab.", 1_500, 1_900, &apps), done(Command::Do(Action::NextTab)));
        assert_eq!(h.heard("Turn the volume up.", 2_500, 3_000, &apps), done(Command::Do(Action::VolumeUp)));
        assert_eq!(h.heard("Set the volume to 50.", 3_500, 4_200, &apps), done(Command::Do(Action::Volume(50))));
        let press = Chord { command: true, ..Chord::key(Key::Char('c')) };
        assert_eq!(h.heard("Press command C.", 4_500, 5_000, &apps), done(Command::Do(Action::Press(press))));
        assert_eq!(h.heard("Start notes.", 5_500, 6_000, &apps), done(Command::Notes { start: true }));
        assert_eq!(h.heard("That was fun.", 6_500, 7_000, &apps), None, "only commands after a command");
    }

    #[test]
    fn the_new_commands_need_the_wake_word() {
        let (mut h, apps) = on();
        for said in ["Next tab.", "Take a screenshot.", "Lock the screen.", "Volume 50.", "Start notes.", "Pause."] {
            assert_eq!(h.heard(said, 0, 500, &apps), None, "{said}");
        }
        assert_eq!(h.state(), State::Waiting);
    }

    #[test]
    fn talk_about_songs_and_screenshots_is_typed() {
        let (mut h, apps) = on();
        assert_eq!(
            h.heard("Hey computer, the next song on the album was great.", 0, 2_000, &apps),
            typed("the next song on the album was great.")
        );
        assert_eq!(
            h.heard("Hey computer, I'll take a screenshot later and send it to you.", 5_000, 7_000, &apps),
            typed("I'll take a screenshot later and send it to you.")
        );
    }

    #[test]
    fn a_spotted_wake_word_counts_too() {
        let (mut h, apps) = on();
        h.wake(500);
        assert_eq!(h.heard("Undo.", 600, 1_000, &apps), done(Command::Edit(Edit::Undo)));
    }

    #[test]
    fn typed_words_are_read_clean() {
        let (mut h, apps) = on();
        assert_eq!(h.heard("Type, um, ask the the frigade team.", 0, 900, &apps), typed("ask the Frigade team."));
        assert_eq!(h.heard("Type um.", 3_000, 3_500, &apps), None);
    }

    #[test]
    fn goes_back_to_waiting() {
        let (mut h, _) = on();
        h.wake(0);
        h.tick(AWAKE_MS - 1);
        assert!(matches!(h.state(), State::Awake { .. }));
        h.tick(AWAKE_MS);
        assert_eq!(h.state(), State::Waiting);
    }

    #[test]
    fn double_tap() {
        let mut t = DoubleTap::default();
        assert!(!t.tap(0));
        assert!(t.tap(300));
        assert!(!t.tap(500), "a third tap starts again");
        assert!(!t.tap(500 + DOUBLE_TAP_MS + 1));
        t.other_key();
        assert!(!t.tap(1_000));
    }
}
