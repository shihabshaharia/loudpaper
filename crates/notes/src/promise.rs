// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Whether someone really said they'd do a next step: the model copies the line where they did, and it has to be in the
//! transcript, be theirs, and sound like a promise, or like a yes to a request. A small model asked for next steps finds
//! some whether there were any or not: of 23 it gave for a real call in Hindi and English, none could be shown.
//!
//! English, Hindi and Bangla, the last two in their own letters or English ones.

use crate::meeting::Said;

/// A request and the yes to it are at most this many turns apart.
const ANSWERED_WITHIN: usize = 3;
/// Letters compared: a small model may stop short of a long line's end or go on past it.
const COMPARED: usize = 40;
/// A quote with fewer letters than this has to be a whole line: "Sure" is in many.
const SHORT: usize = 8;
/// A name in front of a quote is no longer than this.
const NAME: usize = 60;

const PROMISES: [&str; 51] = [
    "i'll",
    "we'll",
    "shall",
    "gonna",
    "let's",
    "lets",
    "korbo",
    "debo",
    "dibo",
    "pathabo",
    "dekhbo",
    "janabo",
    "bolbo",
    "jabo",
    "nebo",
    "করব",
    "করবো",
    "দেব",
    "দেবো",
    "দিব",
    "দিবো",
    "যাব",
    "যাবো",
    "পাঠাব",
    "পাঠাবো",
    "দেখব",
    "দেখবো",
    "বলব",
    "বলবো",
    "জানাব",
    "জানাবো",
    "আসব",
    "আসবো",
    "নেব",
    "নেবো",
    "নিব",
    "নিবো",
    "রাখব",
    "রাখবো",
    "লিখব",
    "লিখবো",
    "কিনব",
    "কিনবো",
    "বানাব",
    "বানাবো",
    "আনব",
    "আনবো",
    "খুঁজব",
    "খুঁজবো",
    "বসব",
    "বসবো",
];
const PROMISE_PAIRS: [&str; 11] = [
    "i will",
    "we will",
    "will do",
    "let me",
    "let us",
    "going to",
    "i can",
    "we can",
    "i need to",
    "we need to",
    "we should",
];
/// How a word for what one, or we, will do ends in Hindi, not for what others or things will ("chalega", it'll work):
/// "karunga", "bhej denge", "करूंगा".
const PROMISE_ENDINGS: [&str; 18] = [
    "oonga",
    "unga",
    "oongi",
    "ungi",
    "aunga",
    "enge",
    "engi",
    "ूंगा",
    "ूँगा",
    "ूंगी",
    "ूँगी",
    "ऊंगा",
    "ऊँगा",
    "ऊंगी",
    "ऊँगी",
    "ेंगे",
    "ेंगी",
    "एंगे",
];
/// "Main bhej deta hoon": I'll send it, said as if now.
const NOW_FOR_LATER: [&str; 24] = [
    "deta",
    "deti",
    "dete",
    "leta",
    "leti",
    "lete",
    "karta",
    "karti",
    "karte",
    "dekhta",
    "dekhti",
    "bhejta",
    "देता",
    "देती",
    "देते",
    "लेता",
    "लेती",
    "लेते",
    "करता",
    "करती",
    "करते",
    "देखता",
    "देखती",
    "भेजता",
];
const AM: [&str; 10] = ["hoon", "hun", "hu", "hain", "hai", "हूं", "हूँ", "हैं", "है", "हु"];

const ASKS: [&str; 25] = [
    "can you",
    "could you",
    "would you",
    "will you",
    "please",
    "pls",
    "kar do",
    "kar dena",
    "karna",
    "bhej do",
    "bhej dena",
    "de do",
    "de dena",
    "bata do",
    "bata dena",
    "dekh lo",
    "dekh lena",
    "कर दो",
    "कर देना",
    "भेज दो",
    "भेज देना",
    "दे दो",
    "बता देना",
    "koro",
    "korte parba",
];
const ASK_ENDINGS: [&str; 14] =
    ["dena", "lena", "dijiye", "kariye", "kijiye", "देना", "लेना", "दीजिए", "कीजिए", "करिए", "দিও", "দিয়ো", "করো", "দাও"];
const YES: [&str; 33] = [
    "yes",
    "yeah",
    "yep",
    "sure",
    "ok",
    "okay",
    "alright",
    "absolutely",
    "definitely",
    "haan",
    "haa",
    "han",
    "ha",
    "ji",
    "theek",
    "thik",
    "thikache",
    "accha",
    "achha",
    "acha",
    "bilkul",
    "done",
    "हां",
    "हाँ",
    "जी",
    "ठीक",
    "अच्छा",
    "बिल्कुल",
    "हा",
    "হ্যাঁ",
    "ঠিক",
    "আচ্ছা",
    "জি",
];

pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('’', "'")
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| c.is_ascii_punctuation() || "।“”‘…–—".contains(c)).to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

fn has(words: &[String], phrases: &[&str]) -> bool {
    let text = format!(" {} ", words.join(" "));
    phrases.iter().any(|phrase| text.contains(&format!(" {phrase} ")))
}

pub fn promises(text: &str) -> bool {
    let words = words(text);
    words.iter().any(|w| PROMISES.contains(&w.as_str()) || PROMISE_ENDINGS.iter().any(|e| w.ends_with(e) && w != e))
        || has(&words, &PROMISE_PAIRS)
        || words.windows(2).any(|w| NOW_FOR_LATER.contains(&w[0].as_str()) && AM.contains(&w[1].as_str()))
}

pub fn asks(text: &str) -> bool {
    let words = words(text);
    has(&words, &ASKS) || words.iter().any(|w| ASK_ENDINGS.iter().any(|e| w.ends_with(e)))
}

pub fn agrees(text: &str) -> bool {
    words(text).iter().take(3).any(|w| YES.contains(&w.as_str())) || promises(text)
}

fn letters(text: &str) -> Vec<char> {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Whether the `owner` of a next step could be who said a line: the same name or part of it, or, for someone the
/// transcript has no label for ("The client"), anyone but the person the notes are for.
fn may_be(owner: &str, who: &str, lines: &[Said]) -> bool {
    let same = |who: &str| {
        let (owner, who) = (words(owner), words(who));
        owner == who
            || (who != ["you"] && who[..].first() != Some(&"speaker".into()) && owner.iter().any(|w| who.contains(w)))
    };
    if lines.iter().any(|line| same(&line.who)) { same(who) } else { !who.eq_ignore_ascii_case("you") }
}

/// Whether `quote`, the line the model copied ("Name: words"), shows that `owner` said they'd do something.
pub fn shown(owner: &str, quote: &str, lines: &[Said]) -> bool {
    // the name in front may be one the model worked out ("Priya" for "Speaker 2"): whose line it is, the transcript says
    let said = quote.split_once(": ").filter(|(who, _)| who.chars().count() <= NAME).map_or(quote, |(_, said)| said);
    let copied = letters(said);
    let copied = &copied[..copied.len().min(COMPARED)];
    if copied.is_empty() {
        return false;
    }
    let same = |line: &Said| {
        let line = letters(&line.text);
        if copied.len() < SHORT { line == copied } else { line.windows(copied.len()).any(|part| part == copied) }
    };
    // as the model has them: what one person says in a row is one line
    let mut turns: Vec<Said> = Vec::new();
    for line in lines {
        match turns.last_mut() {
            Some(turn) if turn.who == line.who => turn.text = format!("{} {}", turn.text, line.text),
            _ => turns.push(line.clone()),
        }
    }
    let lines = &turns;
    lines.iter().enumerate().filter(|(_, line)| same(line)).any(|(i, line)| {
        if may_be(owner, &line.who, lines) {
            let before = &lines[i.saturating_sub(ANSWERED_WITHIN)..i];
            promises(said) || agrees(said) && before.iter().any(|l| l.who != line.who && asks(&l.text))
        } else {
            let after = &lines[i + 1..lines.len().min(i + 1 + ANSWERED_WITHIN)];
            asks(said) && after.iter().any(|l| may_be(owner, &l.who, lines) && agrees(&l.text))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(said: &[(&str, &str)]) -> Vec<Said> {
        said.iter().map(|(who, text)| Said { who: (*who).into(), at_ms: 0, text: (*text).into() }).collect()
    }

    #[test]
    fn a_promise_in_the_transcript_by_whoever_is_to_do_it() {
        let said = lines(&[
            ("Riley Chen", "Okay. I'll send the incident report by Monday."),
            ("You", "Great, I guess that's it. I'm just testing now if it works."),
        ]);
        assert!(shown("Riley", "Riley Chen: I'll send the incident report by Monday.", &said));
        assert!(shown("Riley Chen", "\"I'll send the incident report\"", &said));
        assert!(!shown("You", "Riley Chen: I'll send the incident report by Monday.", &said), "someone else's");
        assert!(!shown("You", "You: I guess that's it.", &said), "no promise");
        assert!(!shown("You", "You: I'm just testing now if it works.", &said));
        assert!(!shown("You", "You: I will test it again tomorrow.", &said), "never said");
        assert!(!shown("You", "NONE", &said));
        let unnamed = lines(&[("Speaker 2", "Sure, I'll add the banner."), ("You", "I'll be the backup.")]);
        assert!(shown("Priya", "Sure, I'll add the banner.", &unnamed), "named in the talk, not by a label");
        assert!(shown("Priya", "Priya: Sure, I'll add the banner.", &unnamed));
        assert!(!shown("Priya", "I'll be the backup.", &unnamed));
    }

    #[test]
    fn a_yes_to_a_request_counts_wherever_the_quote_is_from() {
        let said = lines(&[
            ("Asha", "Can you share the new designs by Friday?"),
            ("You", "Yeah, sure."),
            ("Asha", "The weather is nice."),
            ("You", "It is."),
            ("Asha", "It's all quite slow."),
            ("You", "Hmm."),
            ("Asha", "And cold."),
            ("You", "Okay."),
        ]);
        assert!(shown("You", "Asha: Can you share the new designs by Friday?", &said));
        assert!(shown("You", "You: Yeah, sure.", &said));
        assert!(!shown("You", "You: Okay.", &said), "nothing was asked");
        assert!(!shown("Asha", "Asha: Can you share the new designs by Friday?", &said));
    }

    #[test]
    fn promises_in_hindi_and_bangla_in_either_letters() {
        for text in [
            "main kal tak report bhej dunga",
            "agar budget mila to main naya server le loonga",
            "theek hai main abhi bhej deta hoon",
            "hum Monday ko deploy kar denge",
            "मैं कल रिपोर्ट भेज दूंगा",
            "मैं अभी देखता हूँ",
            "আমি কালকে রিপোর্টটা পাঠাব",
            "ami kalke pathabo",
        ] {
            assert!(promises(text), "{text}");
        }
        for text in [
            "yeh wala rang accha hai",
            "mausam bahut garam hai",
            "gaadi tez chal rahi hai",
            "yeh printer chalega nahi",
            "Good, it will be sunny today",
            "খুব ভালো",
            "But I have to restart the printer, then it prints",
            "ab sab theek hai",
            "ये सही चल रहा है",
            "এটা সব ঠিক আছে",
            "হিসাব মিলছে না",
        ] {
            assert!(!promises(text), "{text}");
        }
        let said = lines(&[("Ravi", "mujhe link bhej dena"), ("You", "haan theek hai")]);
        assert!(shown("You", "Ravi: mujhe link bhej dena", &said));
    }
}
