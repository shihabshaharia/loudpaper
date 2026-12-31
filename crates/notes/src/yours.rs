// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! What's to do after a meeting: what the person said they'd do, what they were asked to, and what others said they'd do
//! for them. The person's lines are the ones their own microphone heard, so whose promise it is isn't a guess: the code
//! picks the lines that sound like one, and the model only says whether each is, and what's to be done.

use crate::{
    Error,
    engine::{Engine, Message},
    meeting::{Meeting, Said},
    promise::{agrees, asks, promises, words},
    summary::next_steps,
};
use regex::Regex;
use std::sync::LazyLock;

/// How something came to be on the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// They said they'd do it.
    Said,
    /// Someone asked them to.
    Asked,
    /// Someone else said they'd do it for them.
    Waiting,
}

/// Something to be done: what, the words it was said in, and when in the meeting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Promise {
    pub what: String,
    pub said: String,
    pub at_ms: u64,
    pub kind: Kind,
    /// Who asked for it, or said they'd do it, as the transcript has them; empty when it's the person's own promise.
    pub who: String,
}

/// What sounds like a promise and isn't one of theirs: said of the call itself, for everybody, or of what may be.
const TALK: [&str; 30] = [
    "let me",
    "let us",
    "let's",
    "lets",
    "we can",
    "we should",
    "we need to",
    "we will",
    "we'll",
    "i can see",
    "i can hear",
    "i can say",
    "i can tell",
    "i'll be honest",
    "i'll say",
    "i'll need someone",
    "i'll need somebody",
    "i'll need you",
    "i'll tell you",
    "i will say",
    "i will tell you",
    "is going to",
    "are going to",
    "it's going to",
    "you're going to",
    "they're going to",
    "we're going to",
    "one's gonna",
    "it's gonna",
    "we're gonna",
];
/// "Let me" and "I can" are promises only with work after them: not "let me see", or "I can do twelve percent".
const OFFERS: [&str; 2] = ["let me", "i can"];
const WORK: [&str; 10] = ["send", "create", "make", "write", "fix", "update", "prepare", "book", "email", "arrange"];
/// Being done while they speak, or only an idea.
const NOT_LATER: [&str; 9] =
    ["one second", "one sec", "ek second", "ek sec", "ek minute", "just a second", "hold on", "maybe", "এক সেকেন্ড"];
/// "We" or "they will", in Hindi.
const WE_WILL: [&str; 6] = ["enge", "engi", "ेंगे", "ेंगी", "एंगे", "shall"];
/// "Am", in Hindi: "bhej deta hoon" is one's own, "karte hain" everybody's.
const AM_I: [&str; 5] = ["hoon", "hun", "hu", "हूं", "हूँ"];
/// Lines around one that the model reads with it.
const BEFORE: usize = 4;
const AFTER: usize = 2;
/// The longest a line of those is, in letters.
const LONGEST: usize = 400;
/// The same promise said again comes this soon, a minute.
const AGAIN_MS: u64 = 60_000;
/// The most asked about in one meeting, the last ones: what's agreed is mostly agreed at the end. Of the person's own,
/// and of what others said they'd do.
const MOST: usize = 10;
const MOST_WAITING: usize = 6;
/// A request is answered within this many lines, if it was one to them.
const ANSWERED_WITHIN: usize = 3;
/// Asked of them, and not work: about the call itself, or only a way of speaking.
const ASKED_NOW: [&str; 22] = [
    "can you hear",
    "can you see",
    "could you hear",
    "could you see",
    "can you repeat",
    "could you repeat",
    "say that again",
    "come again",
    "your screen",
    "my screen",
    "the screen",
    "please go ahead",
    "go ahead please",
    "please continue",
    "yes please",
    "mute",
    "unmute",
    "can you imagine",
    "can you believe",
    "one second",
    "hold on",
    "please wait",
];

/// Asked for in so many words. The looser ones of [`asks`] ("kya karna hai", what's to be done?) count only with a yes
/// after them.
const REQUESTS: [&str; 22] = [
    "can you",
    "could you",
    "would you",
    "will you",
    "please",
    "pls",
    "kar dena",
    "bhej do",
    "bhej dena",
    "de dena",
    "bata dena",
    "dekh lena",
    "kar dijiye",
    "bhej dijiye",
    "कर देना",
    "भेज दो",
    "भेज देना",
    "बता देना",
    "পাঠিয়ে দিও",
    "পাঠিয়ে দিয়েন",
    "করে দিও",
    "pathiye dio",
];
/// What somebody else says they'll do is waited for when it's for the person, or work that has something to show.
const FOR_THEM: [&str; 34] = [
    "you",
    "send",
    "share",
    "update",
    "test",
    "review",
    "fix",
    "make",
    "create",
    "prepare",
    "book",
    "email",
    "check",
    "arrange",
    "add",
    "finish",
    "post",
    "brief",
    "run",
    "set",
    "write",
    "build",
    "upload",
    "call",
    "ask",
    "bhej",
    "bana",
    "bata",
    "পাঠাব",
    "পাঠাবো",
    "জানাব",
    "জানাবো",
    "भेज",
    "बता",
];
/// Done while they speak.
const HERE: [&str; 8] = ["screen", "here", "right now", "abhi", "mute", "share my", "this call", "slot"];
/// With more words than this and no end of a sentence, it's a line that wasn't heard well.
const RUNS_ON: usize = 45;
const FEWEST: usize = 4;

/// A line that may be something to do: where it is, the words that sound like it, and how it came up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Maybe {
    pub line: usize,
    pub said: String,
    pub kind: Kind,
    /// The line of the request, when what's said is only a yes to one.
    pub request: Option<usize>,
}

/// What ends a sentence, in English, Hindi and Bangla.
fn sentences(text: &str) -> Vec<&str> {
    text.split_inclusive(['.', '!', '?', '।', '\n']).map(str::trim).filter(|s| !s.is_empty()).collect()
}

/// Lines that sound like something to do: a promise, a yes to something just asked, or a request to the person.
pub fn maybes(meeting: &Meeting) -> Vec<Maybe> {
    let lines = &meeting.lines;
    // everyone on one microphone: "You" may be anybody
    if !meeting.one_side && lines.iter().all(is_you) {
        return Vec::new();
    }
    let mut others: Vec<&str> = lines.iter().filter(|line| !is_you(line)).map(|line| line.who.as_str()).collect();
    others.sort_unstable();
    others.dedup();
    let mut found: Vec<Maybe> = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        let kind = if is_you(line) { Kind::Said } else { Kind::Waiting };
        let promised = |s: &&str| theirs(s) && (is_you(line) || is_waited_for(s));
        let said: Vec<&str> = sentences(&line.text).into_iter().filter(promised).collect();
        // somebody else's request to a third person is none of theirs
        let request = n.checked_sub(1).filter(|&before| {
            let before = &lines[before];
            is_you(before) != is_you(line) && asks(&before.text) && !is_about_now(&before.text)
        });
        if !said.is_empty() {
            found.push(Maybe { line: n, said: said.join(" "), kind, request: None });
        } else if request.is_some() && agrees(&line.text) && !asks(&line.text) && !has(&plain(&line.text), &NOT_LATER) {
            found.push(Maybe { line: n, said: line.text.trim().to_string(), kind, request });
        }
        // asked, and neither promised nor agreed to in so many words
        let to_them = || others.len() == 1 || lines.get(n + 1).is_some_and(is_you);
        if !is_you(line) && to_them() {
            let asked: Vec<&str> = sentences(&line.text).into_iter().filter(|s| is_request(s)).collect();
            if !asked.is_empty() {
                found.push(Maybe { line: n, said: asked.join(" "), kind: Kind::Asked, request: None });
            }
        }
    }
    // a request they then promised or agreed to is that one
    let answers: Vec<usize> = found.iter().filter(|maybe| maybe.kind == Kind::Said).map(|maybe| maybe.line).collect();
    found.retain(|maybe| {
        let after = maybe.line + 1..=maybe.line + ANSWERED_WITHIN;
        maybe.kind != Kind::Asked || !answers.iter().any(|line| after.contains(line))
    });
    found
}

fn is_clear(said: &str) -> bool {
    (FEWEST..=RUNS_ON).contains(&words(said).len())
}

fn is_request(said: &str) -> bool {
    let text = plain(said);
    is_clear(said) && has(&text, &REQUESTS) && !has(&text, &["let's", "lets"]) && !is_about_now(said) && !theirs(said)
}

fn is_waited_for(said: &str) -> bool {
    let text = plain(said);
    is_clear(said) && has(&text, &FOR_THEM) && !has(&text, &HERE)
}

fn is_about_now(asked: &str) -> bool {
    has(&plain(asked), &ASKED_NOW)
}

fn plain(text: &str) -> String {
    format!(" {} ", words(text).join(" "))
}

fn has(plain: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| plain.contains(&format!(" {phrase} ")))
}

/// Whether a sentence of theirs sounds like something they'll do themselves, later.
fn theirs(said: &str) -> bool {
    let text = plain(said);
    if said.ends_with('?') || has(&text, &NOT_LATER) {
        return false;
    }
    if OFFERS.iter().any(|offer| WORK.iter().any(|work| has(&text, &[&format!("{offer} {work}")]))) {
        return true;
    }
    let left = TALK.iter().fold(text, |text, talk| text.replace(&format!(" {talk} "), " "));
    let left: Vec<&str> = left.split_whitespace().filter(|word| !["uh", "um", "er", "hmm"].contains(word)).collect();
    // each word that makes it a promise has to be one's own, and have what's promised after it, or before it in Hindi
    // and Bangla: "so I'll just" was never finished
    left.iter().enumerate().any(|(n, word)| {
        let pair = left.get(n + 1).map(|next| format!("{word} {next}")).unwrap_or_default();
        let english =
            ["i'll", "gonna"].contains(word) || ["i will", "going to", "i need to", "will do"].contains(&pair.as_str());
        if english {
            return left.len() > n + 2 && !["so", "like"].contains(&left[n + 1]);
        }
        let alone = if AM_I.contains(&left.get(n + 1).copied().unwrap_or_default()) { &pair } else { *word };
        n > 0
            && !WE_WILL.iter().any(|end| word.ends_with(end))
            && word.chars().any(char::is_alphabetic)
            && promises(alone)
    })
}

fn is_you(line: &Said) -> bool {
    line.who.eq_ignore_ascii_case("you")
}

/// What the model reads for one: the lines around it, it marked.
fn ask(lines: &[Said], maybe: &Maybe) -> String {
    let from = maybe.line.saturating_sub(BEFORE);
    let to = (maybe.line + 1 + AFTER).min(lines.len());
    let part: Vec<String> = (from..to)
        .map(|n| {
            let text: String = lines[n].text.chars().take(LONGEST).collect();
            format!("{}{}: {text}", if n == maybe.line { ">> " } else { "" }, lines[n].who)
        })
        .collect();
    let who = &lines[maybe.line].who;
    let judged = match maybe.kind {
        Kind::Said => "Is that a promise by You to do a piece of work after this call, such as sending, making, fixing or \
             arranging something? It is not one if You did it during the call, only talked about the call or the screen, \
             spoke of an idea, or meant what somebody else or an app does."
            .to_string(),
        Kind::Asked => format!(
            "Is {who} asking You to do a piece of work after this call, such as sending, checking, making, fixing or \
             arranging something? It is not one if it was done during the call, is only a question to answer now, is about \
             the call or the screen, is asked of somebody else, or You said no to it."
        ),
        Kind::Waiting => format!(
            "Is that a promise by {who} to do a piece of work after this call that You would be waiting for, such as \
             sending, making, fixing or arranging something? It is not one if {who} did it during the call, only talked \
             about the call or the screen, spoke of an idea or of their own day, or meant what somebody else or an app does."
        ),
    };
    let whom = match maybe.kind {
        Kind::Waiting => "Do not write who does it, nor \"I\", \"my\" or \"myself\".",
        _ => "Call whoever You was talking to by their name, or \"them\", never \"you\".",
    };
    format!(
        "Part of a call. \"You\" is the person these notes are for.\n\n{}\n\nIn the line marked >>, {who} said: \"{}\"\n\n\
         {judged}\n\n\
         If it is one, answer with only the task: a short instruction starting with a verb, with what and for whom as \
         the lines have it, and the day only if it was said. Take what \"it\" is from the lines around, and use no name \
         that isn't in them. {whom} If it is not one, or it isn't clear what is to be done, \
         answer only NONE.",
        part.join("\n"),
        maybe.said
    )
}

/// What's to do after the meeting, in the order it was said.
pub fn promised(engine: &mut dyn Engine, meeting: &Meeting) -> Vec<Promise> {
    let lines = &meeting.lines;
    let (waiting, own): (Vec<Maybe>, Vec<Maybe>) =
        maybes(meeting).into_iter().partition(|maybe| maybe.kind == Kind::Waiting);
    let last = |all: &[Maybe], most: usize| all[all.len().saturating_sub(most)..].to_vec();
    let mut found: Vec<Promise> = Vec::new();
    // the person's own first: if the model stops answering, those are the ones to have
    let all: Vec<Maybe> = last(&own, MOST).into_iter().chain(last(&waiting, MOST_WAITING)).collect();
    let asked: Vec<String> = all.iter().map(|maybe| ask(lines, maybe)).collect();
    for (maybe, answer) in all.into_iter().zip(engine.each(&asked, 60)) {
        let Some(what) = task(&answer) else { continue };
        // a yes says little: the words are those of the request
        let (at, said, kind) = match maybe.request {
            Some(request) if maybe.kind == Kind::Said => {
                let asked: Vec<&str> = sentences(&lines[request].text).into_iter().filter(|s| asks(s)).collect();
                (request, asked.join(" "), Kind::Asked)
            }
            _ => (maybe.line, maybe.said.clone(), maybe.kind),
        };
        let who = if kind == Kind::Said { String::new() } else { lines[at].who.clone() };
        let at_ms = lines[at].at_ms;
        // said twice in a row, it's one promise: the later words are the surer
        let verb = |what: &str| what.split_whitespace().next().map(str::to_lowercase);
        let again = |p: &Promise| {
            let soon = at_ms.saturating_sub(p.at_ms) < AGAIN_MS && verb(&p.what) == verb(&what);
            (p.kind == Kind::Waiting) == (kind == Kind::Waiting) && (soon || p.what == what)
        };
        if found.last().is_some_and(again) {
            found.pop();
        }
        found.push(Promise { what, said, at_ms, kind, who });
    }
    found.sort_by_key(|p| (p.kind == Kind::Waiting, p.at_ms));
    found
}

fn task(answer: &str) -> Option<String> {
    let line = answer.lines().map(str::trim).find(|line| !line.is_empty())?;
    let what = line.trim_matches(['-', '*', '"', ' ', '.']);
    if what.is_empty() || what.to_uppercase().starts_with("NONE") {
        return None;
    }
    let mut letters = what.chars();
    Some(letters.next()?.to_uppercase().chain(letters).collect())
}

const ENGLISH: &str = "\n\nExamples:\n\
    Said: \"tell him I uh sent the invoice this morning and ask if he can check the second page\"\n\
    Message: Hi Sam, I sent the invoice this morning. Could you check the second page?\n\
    Said: \"so basically say the room is booked for Monday at 3\"\n\
    Message: Hi Kim, the room is booked for Monday at 3.";
const IN_HINDI: &str = "\n\nExamples:\n\
    Said: \"usko bolo ki design ready hai aur woh kal tak dekh le\"\n\
    Message: Hi Kim, design ready hai. Kal tak dekh lijiye.\n\
    Said: \"bol do maine invoice subah bhej diya tha total 4000 hai\"\n\
    Message: Hi Sam, maine invoice subah bhej diya tha. Total 4000 hai.";
const BANGLA: &str = "\n\nExamples:\n\
    Said: \"ওকে বলো ছবিগুলো পাঠিয়ে দিয়েছি ও যেন একবার দেখে\"\n\
    Message: Hi Omar, ছবিগুলো পাঠিয়ে দিয়েছি। একবার দেখবেন।\n\
    Said: \"বলে দাও মিটিংটা সোমবার বিকাল তিনটায়\"\n\
    Message: Hi Kim, মিটিংটা সোমবার বিকাল তিনটায়।";
/// Hindi in English letters has a few of these.
const HINDI: [&str; 30] = [
    "hai", "hain", "ki", "ka", "ke", "ko", "se", "mein", "maine", "aur", "usko", "unko", "bolo", "bol", "kal", "tak",
    "nahi", "diya", "gaya", "kar", "karo", "karke", "raha", "rahe", "woh", "yeh", "ek", "liye", "toh", "bhi",
];

/// Between two things to do said in one breath.
const MORE: [&str; 9] = ["and", "also", "then", "plus", "aur", "ar", "और", "আর", "এবং"];
/// Said while thinking.
const FILLERS: [&str; 6] = ["uh", "um", "er", "hmm", "okay", "so"];
/// "I have to", which a list needn't say.
const LEFT_OUT: [&str; 8] = ["need", "have", "also", "then", "mujhe", "मुझे", "আমাকে", "আমার"];
/// The most to add at once.
const MOST_ADDED: usize = 8;

/// With a capital, and without the end of a sentence.
fn as_a_task(said: &str) -> String {
    let mut said = said.trim().trim_matches(['-', '*', '"', '.', '।', ',', ' ']);
    while let Some((first, rest)) = said.split_once(' ')
        && FILLERS.contains(&first.trim_end_matches(',').to_lowercase().as_str())
    {
        said = rest.trim_start();
    }
    let mut letters = said.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// Whether what's said may be more than one thing to do: one is put on the list as it is, without the model.
pub fn may_be_several(said: &str) -> bool {
    let words = words(said);
    words.len() > 4 && (said.contains([',', '.', '।', '\n']) || words.iter().any(|word| MORE.contains(&word.as_str())))
        || words.iter().any(|word| FILLERS.contains(&word.as_str()))
}

/// What the person said they need to do, as one line or as several, in their own words. As they said it when the model
/// leaves something out, or puts something in.
pub fn spoken(engine: &mut dyn Engine, said: &str) -> Vec<String> {
    let whole = || vec![as_a_task(said)];
    // one example, in their own language: a small model gives several back as if they were said
    let example = match () {
        () if said.chars().any(|c| ('\u{980}'..='\u{9ff}').contains(&c)) => {
            "\"আমাকে কালকে ব্যাংকে যেতে হবে আর স্যামকে ইনভয়েস পাঠাতে হবে\"\n- কালকে ব্যাংকে যেতে হবে\n- স্যামকে ইনভয়েস পাঠাতে হবে"
        }
        () if said.chars().any(|c| ('\u{900}'..='\u{97f}').contains(&c)) => {
            "\"मुझे सैम को इनवॉइस भेजना है और कल बैंक जाना है\"\n- सैम को इनवॉइस भेजना है\n- कल बैंक जाना है"
        }
        () if words(said).iter().filter(|word| HINDI.contains(&word.as_str())).count() > 1 => {
            "\"mujhe Sam ko invoice bhejna hai aur kal bank jaana hai\"\n- Sam ko invoice bhejna hai\n- Kal bank jaana hai"
        }
        () => {
            "\"um I need to call the bank tomorrow and also send Sam the invoice\"\n- Call the bank tomorrow\n- Send Sam the invoice"
        }
    };
    let asked = format!(
        "A person says out loud what they need to do, and it goes on their list. Write each thing to do on a line of its \
         own, starting with a dash. Keep their words and their language, with every name, number and day. Only leave out \
         \"I need to\" and words like \"um\". Do not split one thing in two, and add nothing.\n\n\
         An example, not to be repeated: {example}\n\n\
         Now write only what is said here: \"{said}\""
    );
    let Ok(answer) = engine.chat_steady(&[Message::user(asked)], words(said).len() * 4 + 60) else { return whole() };
    let tasks: Vec<String> =
        answer.lines().filter(|line| line.trim().starts_with('-')).map(as_a_task).filter(|t| !t.is_empty()).collect();
    let (spoken, written) = (words(said), words(&tasks.join(" ")));
    let known = |word: &&String| spoken.contains(word);
    let left_out =
        |word: &&String| word.chars().count() > 3 && !written.contains(word) && !LEFT_OUT.contains(&word.as_str());
    let fits = (1..=MOST_ADDED).contains(&tasks.len())
        && written.iter().filter(known).count() * 10 >= written.len() * 9
        && spoken.iter().filter(left_out).count() <= 1;
    if fits { tasks } else { whole() }
}

/// A message to `to` about something the person is to do, or with `waits` something `to` said they'd do, written from what they said they want to tell them. None when
/// it says more than they did, or nothing: then their own words are better. Only ever shown to them, to change and send.
pub fn reply(
    engine: &mut dyn Engine,
    to: Option<&str>,
    what: &str,
    waits: bool,
    said: &str,
) -> Result<Option<String>, Error> {
    let about = if waits { "they had said they would do" } else { "the person is to do" };
    let whom = to.map_or("someone they work with".to_string(), |name| format!("{name}, someone they work with"));
    let greets = to.map_or(String::new(), |name| format!(" Start with \"Hi {name},\"."));
    // in examples of their own language only: with others beside them, the model on this computer turns it into English
    let (language, examples) = match () {
        () if said.chars().any(|c| ('\u{980}'..='\u{9ff}').contains(&c)) => ("Bangla, in Bangla letters", BANGLA),
        () if said.chars().any(|c| ('\u{900}'..='\u{97f}').contains(&c)) => ("Hindi, in Devanagari letters", ""),
        () if words(said).iter().filter(|word| HINDI.contains(&word.as_str())).count() > 1 => {
            ("Hindi, in English letters", IN_HINDI)
        }
        () => ("English", ENGLISH),
    };
    let asked = format!(
        "A person says out loud what they want to tell someone, and you write it as the message they send, in {language}. \
         They speak ABOUT the one it goes to; the message speaks TO them. Leave out what is only for you, such as \
         \"tell him that\". Write in the first person, warm and plain, in one to four proper sentences, with the words they \
         used. Keep every fact, name, number and day. Add nothing: no promise, reason or question they didn't say, and no \
         sign-off.{examples}\n\n\
         This message goes to {whom}. It is about something {about}: \"{what}\".{greets}\n\
         Said: \"{said}\"\n\
         Answer with only the message, in {language}."
    );
    let answer = engine.chat_steady(&[Message::user(asked)], said.split_whitespace().count() * 4 + 60)?;
    Ok(kept_to(to, what, said, &answer))
}

/// The message, if it's no longer than what was said allows, has no number or question that wasn't said, and is still in
/// the words they used: a small model may translate Hindi or Bangla.
fn kept_to(to: Option<&str>, what: &str, said: &str, message: &str) -> Option<String> {
    let message = message.trim().trim_matches('"').trim();
    let numbers = |text: &str| -> Vec<String> {
        text.split(|c: char| !c.is_numeric()).filter(|run| !run.is_empty()).map(String::from).collect()
    };
    let known = numbers(&format!("{} {what} {said}", to.unwrap_or_default()));
    let (many, most) = (message.split_whitespace().count(), said.split_whitespace().count() * 2 + 14);
    let bare = |text: &str| -> Vec<String> {
        let trim = |word: &str| word.trim_matches(|c: char| c.is_ascii_punctuation() || c == '।').to_lowercase();
        text.split_whitespace().map(trim).filter(|word| !word.is_empty()).collect()
    };
    let (spoken, written) = (bare(&format!("hi {} {said}", to.unwrap_or_default())), bare(message));
    let theirs = written.iter().filter(|word| spoken.contains(word)).count();
    const ASKED: [&str; 17] = [
        "ask", "could", "can", "would", "will", "if", "whether", "what", "when", "how", "which", "kya", "pucho",
        "puchna", "poocho", "কি", "কী",
    ];
    let asks = said.contains('?') || spoken.iter().any(|word| ASKED.contains(&word.as_str()));
    let fits = theirs * 2 >= written.len()
        && (asks || !message.contains('?'))
        && !message.is_empty()
        && many <= most
        && numbers(message).iter().all(|number| known.contains(number));
    fits.then(|| message.to_string())
}

/// The longest the words under a promise are, in letters.
const WORDS_LONGEST: usize = 180;

/// "12:31", or "1:02:31".
fn clock(at_ms: u64) -> String {
    let seconds = at_ms / 1_000;
    match (seconds / 3_600, seconds / 60 % 60, seconds % 60) {
        (0, minutes, seconds) => format!("{minutes}:{seconds:02}"),
        (hours, minutes, seconds) => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// On one line, without the marks its line has around it, and cut at a word when it's long.
fn short(said: &str) -> String {
    let said = said.replace(['“', '”'], "\"");
    let mut short = String::new();
    for word in said.split_whitespace() {
        if short.chars().count() + word.chars().count() > WORDS_LONGEST {
            return short + "…";
        }
        if !short.is_empty() {
            short.push(' ');
        }
        short.push_str(word);
    }
    short
}

/// Where something to do came from, as the summary has it under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub at_ms: u64,
    pub said: String,
    pub kind: Kind,
    /// Who asked, or said they'd do it; empty when it's the person's own promise.
    pub who: String,
}

/// When in the meeting `what` came up, in which words and whose. None for one written before 30 December 2026, or since
/// changed by hand.
pub fn origin(summary: &str, what: &str) -> Option<Origin> {
    static SAID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s+- (?:(\d+):)?(\d+):(\d\d) (?:([^“”]+): )?“(.+)”\s*$").unwrap());
    let lines: Vec<&str> = summary.lines().collect();
    lines.windows(2).find_map(|pair| {
        let steps = next_steps(&format!("## Next steps\n{}", pair[0]));
        let (owner, _) = steps.into_iter().find(|(_, step)| step == what)?;
        let said = SAID.captures(pair[1])?;
        let number = |n: usize| said.get(n).map_or(Some(0), |m| m.as_str().parse::<u64>().ok());
        let at_ms = ((number(1)? * 60 + number(2)?) * 60 + number(3)?) * 1_000;
        let (kind, who) = match (is_owner(&owner), said.get(4)) {
            (false, _) => (Kind::Waiting, owner),
            (true, Some(who)) => (Kind::Asked, who.as_str().to_string()),
            (true, None) => (Kind::Said, String::new()),
        };
        Some(Origin { at_ms, said: said[5].to_string(), kind, who })
    })
}

fn is_owner(who: &str) -> bool {
    crate::to_do::is_you(who)
}

/// What sounds like having done something: "I sent Dev the numbers", "report bhej diya".
const DONE: [&str; 34] = [
    "i sent",
    "i've sent",
    "i have sent",
    "i already sent",
    "i've already sent",
    "i fixed",
    "i've fixed",
    "i have fixed",
    "i finished",
    "i've finished",
    "i have finished",
    "i've already finished",
    "i updated",
    "i've updated",
    "i have updated",
    "i made",
    "i've made",
    "i booked",
    "i've booked",
    "i shared",
    "i've shared",
    "i emailed",
    "i've emailed",
    "i did the",
    "i've done",
    "i have done",
    "bhej diya",
    "bhej di",
    "kar diya",
    "kar di",
    "bana diya",
    "পাঠিয়ে দিয়েছি",
    "পাঠিয়েছি",
    "করে দিয়েছি",
];
/// Words that say nothing of which piece of work is meant.
const COMMON: [&str; 40] = [
    "send",
    "sent",
    "make",
    "made",
    "update",
    "updated",
    "create",
    "work",
    "them",
    "they",
    "that",
    "this",
    "then",
    "with",
    "from",
    "have",
    "will",
    "your",
    "about",
    "after",
    "before",
    "over",
    "today",
    "tomorrow",
    "yesterday",
    "morning",
    "week",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "already",
    "just",
    "done",
    "diya",
    "finish",
    "finished",
    "bhej",
    "what",
];

fn telling(text: &str) -> Vec<String> {
    let plain = |word: String| word.strip_suffix('s').map(str::to_string).filter(|w| w.len() > 3).unwrap_or(word);
    words(text)
        .into_iter()
        .filter(|word| word.chars().count() > 3 && !COMMON.contains(&word.as_str()))
        .map(plain)
        .collect()
}

/// Of `open` promises, each what's to be done with the words it was made in, those that a line in this meeting sounds
/// like having kept, and that line: one of the person's, or with `others` one of somebody else's. By the words alone, and
/// only ever to ask them about.
pub fn kept(meeting: &Meeting, open: &[(String, String)], others: bool) -> Vec<(usize, String)> {
    // everyone on one microphone: "You" may be anybody
    if !meeting.one_side && meeting.lines.iter().all(is_you) {
        return Vec::new();
    }
    let mut found: Vec<(usize, String)> = Vec::new();
    for said in meeting.lines.iter().filter(|line| is_you(line) != others).flat_map(|line| sentences(&line.text)) {
        if said.ends_with('?') || !has(&plain(said), &DONE) {
            continue;
        }
        let said_words = telling(said);
        let shared = |(what, made): &(String, String)| {
            let mut words = telling(what);
            words.extend(telling(made));
            said_words.iter().filter(|word| words.contains(word)).count()
        };
        let best = open.iter().enumerate().map(|(n, one)| (shared(one), n)).filter(|(many, _)| *many > 0);
        // of two as likely, the newer, which is first
        if let Some((_, n)) = best.max_by_key(|(many, n)| (*many, std::cmp::Reverse(*n)))
            && found.iter().all(|(other, _)| *other != n)
        {
            found.push((n, short(said)));
        }
    }
    found
}

/// The notes with what's to do at the end, as "Next steps", each with when it was said and how; as they were when it was
/// nothing.
pub fn with_promises(notes: &str, promises: &[Promise]) -> String {
    if notes.trim().is_empty() || promises.is_empty() {
        return notes.to_string();
    }
    let steps: Vec<String> = promises
        .iter()
        .map(|p| {
            let (owner, asked) = match p.kind {
                Kind::Said => ("You", String::new()),
                Kind::Asked => ("You", format!("{}: ", p.who)),
                Kind::Waiting => (p.who.as_str(), String::new()),
            };
            format!("- **{owner}:** {}\n  - {} {asked}“{}”", p.what, clock(p.at_ms), short(&p.said))
        })
        .collect();
    format!("{}\n\n## Next steps\n{}", notes.trim_end(), steps.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Fake;
    use std::path::Path;

    fn meeting(said: &[(&str, &str)]) -> Meeting {
        let text: Vec<String> = said.iter().map(|(who, what)| format!("{who}: {what}")).collect();
        let mut meeting = Meeting::parse(Path::new("m.md"), "", &text.join(" "));
        meeting.lines = said
            .iter()
            .enumerate()
            .map(|(n, (who, text))| Said { who: (*who).into(), at_ms: n as u64 * 90_000, text: (*text).into() })
            .collect();
        meeting
    }

    #[test]
    fn what_one_will_do_oneself_is_a_promise_and_talk_of_the_call_is_not() {
        for said in [
            "I'll send the deck tomorrow.",
            "Yeah um so I'll uh do the actual email.",
            "Okay, then let me create a list for you.",
            "I can send it over.",
            "I'm gonna work on the fundraiser section.",
            "main kal tak report bhej dunga",
            "Main unse khud baat karta hoon.",
            "আমি কালকে রিপোর্টটা পাঠাব",
        ] {
            assert!(theirs(said), "{said}");
        }
        for said in [
            "Let me share my screen.",
            "Let's see how it goes.",
            "Let me know if anything comes up.",
            "For three years I can do twelve percent.",
            "I can see my screen though.",
            "We need to send an email.",
            "Maybe we can send it on.",
            "Yeah, I've already got it, so I'll just",
            "I think this one's gonna be",
            "Should I say I'll send it?",
            "kabhi kabhi aisa bhi karte hain",
            "ek second main chek karta hoon",
        ] {
            assert!(!theirs(said), "{said}");
        }
    }

    #[test]
    fn a_promise_is_whoever_said_its_and_a_yes_is_to_the_request() {
        let call = meeting(&[
            ("Riley Chen", "I'll send the report."),
            ("You", "Great."),
            ("Riley Chen", "Can you share the designs by Friday?"),
            ("You", "Yeah, sure."),
        ]);
        let is = |line, said: &str, kind, request| Maybe { line, said: said.into(), kind, request };
        assert_eq!(
            maybes(&call),
            [is(0, "I'll send the report.", Kind::Waiting, None), is(3, "Yeah, sure.", Kind::Said, Some(2)),],
            "the request and the yes to it are one"
        );
        let one_microphone = meeting(&[("You", "I'll send the report."), ("You", "Thanks.")]);
        assert_eq!(maybes(&one_microphone), [], "may be anybody's");
    }

    #[test]
    fn the_model_judges_each_and_the_notes_end_with_them() {
        let call = meeting(&[
            ("Riley Chen", "What about the deck?"),
            ("You", "I'll send the deck on Friday."),
            ("Riley Chen", "Good."),
            ("You", "I'll be the odd one out then."),
        ]);
        let mut engine = Fake::new(|m: &[Message]| {
            if m[0].content.contains("You said: \"I'll send the deck") {
                "- send the deck to Riley on Friday."
            } else {
                "NONE"
            }
            .into()
        });
        let found = promised(&mut engine, &call);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].said.as_str(), found[0].at_ms), ("I'll send the deck on Friday.", 90_000));
        let notes = with_promises("## Deck\n- Nearly there", &found);
        assert_eq!(
            notes,
            "## Deck\n- Nearly there\n\n## Next steps\n- **You:** Send the deck to Riley on Friday\n  - 1:30 “I'll send the deck on Friday.”"
        );
        assert_eq!(
            origin(&notes, "Send the deck to Riley on Friday"),
            Some(Origin {
                at_ms: 90_000,
                said: "I'll send the deck on Friday.".into(),
                kind: Kind::Said,
                who: String::new()
            })
        );
        assert_eq!(origin(&notes, "Call Dev"), None);
        assert_eq!(origin("## Next steps\n- **You:** call Dev", "Call Dev"), None, "from before they were kept");
        assert_eq!(crate::to_do::yours(&notes), ["Send the deck to Riley on Friday"]);
        assert_eq!(with_promises("## Deck", &[]), "## Deck");
    }

    #[test]
    fn what_was_asked_of_them_and_what_they_wait_for_are_told_apart() {
        let call = meeting(&[
            ("Riley Chen", "Can you hear me? Can you have a look at the logo on the sign?"),
            ("You", "Is it stretched?"),
            ("Riley Chen", "It is. I'll get you the final prices tomorrow."),
            ("You", "Could you send me the photos too?"),
            ("Riley Chen", "Yes, sure."),
            ("You", "Great. Bye."),
        ]);
        let mut engine = Fake::new(|m: &[Message]| {
            let asked = &m[0].content;
            match () {
                () if asked.contains("said: \"Can you have a look at the logo") => "Check the logo on the sign",
                () if asked.contains("said: \"I'll get you") => "Send the final prices tomorrow",
                () if asked.contains("said: \"Yes, sure") => "Send the photos",
                () => "NONE",
            }
            .into()
        });
        let found = promised(&mut engine, &call);
        let kinds: Vec<_> = found.iter().map(|p| (p.kind, p.who.as_str(), p.what.as_str())).collect();
        assert_eq!(
            kinds,
            [
                (Kind::Asked, "Riley Chen", "Check the logo on the sign"),
                (Kind::Waiting, "Riley Chen", "Send the final prices tomorrow"),
                (Kind::Waiting, "Riley Chen", "Send the photos"),
            ]
        );
        let notes = with_promises("## Sign\n- Stretched", &found);
        for p in &found {
            let from = origin(&notes, &p.what).unwrap();
            assert_eq!((from.kind, from.who, from.said), (p.kind, p.who.clone(), p.said.clone()));
        }
        assert_eq!(crate::to_do::yours(&notes), ["Check the logo on the sign"], "only theirs to do");
        assert_eq!(crate::to_do::items(&notes).len(), 3);
        // of what a model wrote by itself, only the person's is taken
        assert_eq!(crate::to_do::items("## Next steps\n- **Ana:** new photos\n- **You:** call Dev"), ["Call Dev"]);
    }

    #[test]
    fn a_request_among_others_is_theirs_only_when_they_answer_it() {
        let among = |answers: &str| {
            let call = meeting(&[
                ("Riley Chen", "Can you check the form by Monday?"),
                (answers, "What's wrong with it?"),
                ("Dev Patel", "Hmm."),
                ("You", "Hello."),
            ]);
            maybes(&call).iter().filter(|maybe| maybe.kind == Kind::Asked).count()
        };
        assert_eq!((among("You"), among("Dev Patel")), (1, 0));
    }

    #[test]
    fn those_found_before_the_model_stops_are_kept() {
        let call = meeting(&[
            ("Riley Chen", "Hi."),
            ("You", "I'll send the deck on Friday."),
            ("Riley Chen", "I'll send the prices."),
        ]);
        let mut engine =
            Fake::new(|m: &[Message]| if m[0].content.contains("You said:") { "Send the deck" } else { "" }.into());
        assert_eq!(promised(&mut engine, &call).len(), 1);
    }

    #[test]
    fn what_they_say_they_did_is_asked_about_when_it_is_one_of_the_promises() {
        let one = |what: &str, said: &str| (what.to_string(), said.to_string());
        let open = [
            one("Send the December numbers to Dev", "Main kal tak numbers bhej dunga."),
            one("Fix the booking form", "Let me fix the form on phones."),
        ];
        let call = meeting(&[
            ("Riley Chen", "I sent the numbers."),
            ("You", "Good. I sent Dev the numbers this morning."),
            ("You", "I sent an email. Did I say I fixed the form?"),
        ]);
        assert_eq!(kept(&call, &open, false), [(0, "I sent Dev the numbers this morning.".into())]);
        assert_eq!(kept(&call, &open, true), [(0, "I sent the numbers.".into())], "somebody else's");
        assert_eq!(kept(&meeting(&[("You", "I fixed the form.")]), &open, false), [], "may be anybody's");
        assert_eq!((clock(3_751_000), clock(3_000)), ("1:02:31".into(), "0:03".into()));
        assert!(short(&"many words ".repeat(40)).ends_with('…'));
    }

    #[test]
    fn several_things_said_at_once_are_each_on_a_line_and_nothing_is_lost() {
        let said = "um I need to book the room for Monday and renew the domain by the eighth";
        assert!(may_be_several(said) && !may_be_several("Call Dev") && !may_be_several("Book the room for Monday"));
        let split = |answer: &'static str| spoken(&mut Fake::new(move |_: &[Message]| answer.to_string()), said);
        let two = ["Book the room for Monday", "Renew the domain by the eighth"];
        assert_eq!(split("- book the room for Monday\n- renew the domain by the eighth."), two);
        let whole = [as_a_task(said)];
        assert_eq!(split("- Book the room for Monday"), whole, "one left out");
        assert_eq!(split("- Book the room for Monday\n- Renew the domain by the eighth\n- Tell Kim about it"), whole);
        assert_eq!(split("Sure!"), whole);
    }

    #[test]
    fn a_message_says_no_more_than_they_did() {
        let said = "tell her the deck is ready and page 6 changed the most";
        let kept = |message: &str| kept_to(Some("Riley"), "Send the deck by Friday", said, message);
        let message = "Hi Riley, the deck is ready. Page 6 changed the most.";
        assert_eq!(kept(&format!("\"{message}\"\n")), Some(message.into()));
        assert_eq!(kept("Hi Riley, the deck is ready. All 24 pages are done."), None, "a number of its own");
        assert_eq!(kept(&"the deck is ready ".repeat(20)), None);
        assert_eq!(kept(" "), None);
        assert_eq!(kept("Hi Riley, the deck is ready. Could you look at it?"), None, "a question of its own");
        assert_eq!(kept("Hi Riley, prezentatsiya gotova. Stranitsa 6 izmenilas."), None, "translated");
        let mut engine = Fake::new(|_: &[Message]| message.to_string());
        assert_eq!(reply(&mut engine, Some("Riley"), "Send the deck", false, said).unwrap(), Some(message.into()));
    }
}
