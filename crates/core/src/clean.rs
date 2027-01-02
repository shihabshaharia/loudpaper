// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/shared/cleanRead.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).
// Changed: Rust, the meeting-transcript half left out for now, and Bangla left alone.

//! Speech without its clutter: "um", "uh" and "I I think" come out before the words are typed.
//!
//! Careful on purpose: a word goes only when it is a filler, or the same word said again straight after. Numbers, names,
//! negations and quoted text are never touched, and anything that could be grammar ("that that", "had had") stays.

use crate::lang::{Language, has_bangla, has_devanagari, is_word_char, repair_indic};
use crate::numbers::in_digits;

/// Sounds that are only thinking aloud.
const FILLERS: &[&str] =
    &["um", "umm", "uhm", "uh", "uhh", "uhhh", "erm", "er", "ehh", "hmm", "hm", "hmmm", "mm", "mmm", "mh"];
/// A listener's yes: clutter inside a sentence, but a whole line of it can be an answer.
const SOFT: &[&str] = &["mm-hmm", "mhm", "uh-huh"];
/// Bangla's "um" and "uh", as the Bangla model writes them.
const BANGLA_FILLERS: &[&str] = &["আহ", "উম", "উমম", "উহ", "হুম", "হুমম"];
/// Endings the Bangla model writes as words of their own ("ফাইল টা"): they belong on the word before ("ফাইলটা"). None
/// is a word by itself.
const BANGLA_ENDINGS: &[&str] = &[
    "টা",
    "টার",
    "টাকে",
    "টায়",
    "টাতে",
    "টি",
    "টির",
    "টিকে",
    "টিতে",
    "টো",
    "টুকু",
    "গুলো",
    "গুলোর",
    "গুলোকে",
    "গুলোতে",
    "গুলি",
    "গুলির",
    "গুলিকে",
    "গুলিতে",
    "গুলা",
    "খানা",
    "খানি",
    "দের",
    "দেরকে",
];
/// Small words people stutter on. "that", "had", "is", "do" and "to" are left out: doubling them can be grammar.
const STUTTER: &[&str] = &[
    "i", "i'm", "i've", "i'll", "i'd", "me", "my", "we", "we're", "we've", "we'll", "us", "our", "you", "you're",
    "you've", "your", "he", "he's", "she", "she's", "it", "it's", "its", "they", "they're", "their", "them", "this",
    "these", "those", "there", "there's", "here", "the", "a", "an", "and", "but", "or", "so", "if", "then", "because",
    "cause", "of", "in", "on", "at", "for", "with", "from", "by", "about", "as", "into", "was", "were", "are", "be",
    "been", "have", "has", "can", "could", "will", "would", "should", "just", "like", "what", "what's", "which", "who",
    "when", "where", "why", "how", "yeah", "yes", "no", "okay", "ok", "well", "oh", "all", "any", "some", "that's",
    "don't", "didn't", "doesn't", "can't", "won't", "isn't", "wasn't", "also", "maybe",
];
const NUMBER_WORDS: &[&str] = &[
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
    "thirty",
    "forty",
    "fifty",
    "sixty",
    "seventy",
    "eighty",
    "ninety",
    "hundred",
    "thousand",
    "million",
    "billion",
];
/// Said twice across a comma, these are still a stutter ("No, no"); others can be grammar ("paint it, it dries").
const COMMA_STUTTER: &[&str] = &[
    "yeah", "yes", "no", "okay", "ok", "oh", "well", "i", "i'm", "i've", "we", "we're", "they", "they're", "he", "she",
    "my", "our", "your", "their", "and", "but", "or", "of", "in", "on", "at", "for", "with", "from", "the", "a", "an",
];
/// "was, like, wow" quotes someone: that like stays.
const BE: &[&str] = &[
    "be", "been", "being", "is", "was", "were", "are", "am", "i'm", "he's", "she's", "it's", "we're", "they're",
    "you're",
];
/// A phrase ending on these is a list said aloud ("this and this and this").
const LISTING: &[&str] = &["and", "or"];
/// Before an aside, these keep their comma: "Sure, um, the plan".
const INTERJECTIONS: &[&str] =
    &["yeah", "yes", "no", "okay", "ok", "so", "well", "oh", "right", "sure", "alright", "cool", "hey", "hi", "now"];
/// After an aside, these start a new part of the sentence, so the comma before the aside stays.
const STARTS_CLAUSE: &[&str] = &[
    "i", "i'm", "i've", "i'll", "i'd", "we", "we're", "we'll", "you", "you're", "it", "it's", "they", "they're", "he",
    "he's", "she", "she's", "this", "that", "that's", "there", "there's", "so", "and", "but", "or", "because", "if",
    "when", "then", "yeah", "yes", "no", "okay",
];
/// Common English words other languages rarely write.
const ENGLISH: &[&str] = &[
    "the", "and", "to", "of", "you", "i", "it", "that", "is", "was", "we", "this", "for", "with", "but", "they",
    "what", "have", "be", "are", "not", "just", "like", "yeah", "there", "can", "do", "don't", "it's", "i'm", "my",
    "your", "about", "know", "think",
];

#[derive(Clone, Debug)]
struct Token {
    lead: String,
    core: String,
    trail: String,
    quoted: bool,
}

fn is(list: &[&str], word: &str) -> bool {
    list.contains(&word)
}

fn word_of(core: &str) -> String {
    core.to_lowercase().replace(['’', '‘'], "'")
}

fn ends_sentence(s: &str) -> bool {
    s.contains(['.', '?', '!', '…'])
}

fn is_number(core: &str) -> bool {
    core.chars().any(char::is_numeric) || is(NUMBER_WORDS, &word_of(core))
}

fn capitalized(core: &str) -> bool {
    core.chars().next().is_some_and(char::is_uppercase)
}

fn starts_lower(core: &str) -> bool {
    core.chars().next().is_some_and(char::is_lowercase)
}

/// I, I'm, I've: capitalized but not a name.
fn is_i(core: &str) -> bool {
    is(&["i", "i'm", "i've", "i'll", "i'd"], &word_of(core))
}

fn capitalize(token: &mut Token) {
    let mut chars = token.core.chars();
    if let Some(first) = chars.next() {
        token.core = first.to_uppercase().chain(chars).collect();
    }
}

fn tokenize(text: &str) -> Vec<Token> {
    let mut in_quote = false;
    text.split_whitespace()
        .map(|raw| {
            let start = raw.find(is_word_char).unwrap_or(raw.len());
            let end = raw.char_indices().rev().find(|(_, c)| is_word_char(*c)).map_or(start, |(i, c)| i + c.len_utf8());
            let (lead, core, trail) = (&raw[..start], &raw[start..end], &raw[end..]);
            let opens = lead.contains(['"', '“']);
            let closes = trail.contains(['"', '”']) || (lead.contains(['"', '”']) && in_quote && core.is_empty());
            let quoted = in_quote || opens;
            if opens && !closes {
                in_quote = true;
            } else if closes {
                in_quote = false;
            }
            Token { lead: lead.into(), core: core.into(), trail: trail.into(), quoted }
        })
        .collect()
}

fn untokenize(tokens: &[Token]) -> String {
    tokens.iter().map(|t| format!("{}{}{}", t.lead, t.core, t.trail)).collect::<Vec<_>>().join(" ")
}

/// How many words the filler at `i` takes (0: it isn't one). "you know" and "like" count only where set off as an aside.
fn filler_at(tokens: &[Token], i: usize, keep_soft: bool) -> usize {
    let t = &tokens[i];
    let w = word_of(&t.core);
    let prev = i.checked_sub(1).map(|p| &tokens[p]);
    let next = tokens.get(i + 1);
    let next_word = next.map(|n| word_of(&n.core)).unwrap_or_default();
    if t.quoted || !t.lead.is_empty() {
        return 0;
    }
    // "uh oh" is alarm, not a filler
    if is(FILLERS, &w) {
        return usize::from(!(w == "uh" && next_word == "oh"));
    }
    if is(SOFT, &w) {
        // after a question, or a dash that hands over to another voice, it is an answer
        let answers = prev.is_some_and(|p| {
            p.trail.ends_with('?') || matches!(format!("{}{}", p.lead, p.trail).as_str(), "-" | "–" | "—")
        });
        return usize::from(!(keep_soft || answers));
    }
    let set_off = prev.is_none_or(|p| p.trail.ends_with([',', '.', '?', '!', '…']));
    if w == "you"
        && t.trail.is_empty()
        && next_word == "know"
        && set_off
        && next.is_some_and(|n| !n.quoted && n.trail.starts_with([',', '.', '?', '!', '…']))
    {
        return 2;
    }
    // "like, five of them" means about five. A line can start mid-sentence, so only a capital Like opens one.
    let like_aside = match prev {
        Some(p) => set_off && !is(BE, &word_of(&p.core)),
        None => capitalized(&t.core),
    };
    if w == "like" && t.trail == "," && like_aside && next.is_some_and(|n| !is_number(&n.core)) {
        return 1;
    }
    0
}

fn drop_fillers(tokens: &[Token]) -> Vec<Token> {
    // a line of only mm-hmm (and fillers) is someone saying yes: it stays
    let keep_soft = tokens.iter().all(|t| {
        let w = word_of(&t.core);
        is(FILLERS, &w) || is(SOFT, &w)
    });
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut cap_next = false;
    let mut i = 0;
    while i < tokens.len() {
        let n = filler_at(tokens, i, keep_soft);
        if n == 0 {
            let mut t = tokens[i].clone();
            if cap_next && starts_lower(&t.core) {
                capitalize(&mut t);
            }
            cap_next = false;
            out.push(t);
            i += 1;
            continue;
        }
        // "…the garden, you know?" asks nothing: the sentence ends plainly
        let end = if n == 2 { tokens[i + 1].trail.replacen('?', ".", 1) } else { tokens[i].trail.clone() };
        let starts_sentence = out.last().is_none_or(|p| ends_sentence(&p.trail));
        let after = tokens.get(i + n).map(|t| word_of(&t.core)).unwrap_or_default();
        if let Some(prev) = out.last_mut() {
            if ends_sentence(&end) {
                // the filler held the end of the sentence: it moves to the word before
                if !ends_sentence(&prev.trail) {
                    if prev.trail.ends_with(',') {
                        prev.trail.pop();
                    }
                    prev.trail.push_str(&end.replace(',', ""));
                }
            } else if prev.trail.ends_with(',')
                && end.contains(',')
                && !is(INTERJECTIONS, &word_of(&prev.core))
                && !is(STARTS_CLAUSE, &after)
            {
                // the commas were only the aside's: "The cake was, you know, fine"
                prev.trail.pop();
            }
        }
        if starts_sentence && capitalized(&tokens[i].core) {
            cap_next = true;
        }
        i += n;
    }
    out
}

/// The same `n` words twice from `i`, where saying them once loses nothing.
fn repeat_at(tokens: &[Token], i: usize, n: usize, english: bool) -> bool {
    if i + 2 * n > tokens.len() {
        return false;
    }
    let (a, b) = (&tokens[i..i + n], &tokens[i + n..i + 2 * n]);
    if a.iter().zip(b).any(|(x, y)| x.core.is_empty() || word_of(&x.core) != word_of(&y.core)) {
        return false;
    }
    if a.iter().chain(b).any(|t| t.quoted || is_number(&t.core)) {
        return false;
    }
    // only the copies' last words may carry punctuation
    if a[..n - 1].iter().chain(&b[..n - 1]).any(|t| !t.trail.is_empty()) || b.iter().any(|t| !t.lead.is_empty()) {
        return false;
    }
    // a capital after the first copy is a name or a new sentence
    if capitalized(&b[0].core) && !is_i(&b[0].core) {
        return false;
    }
    let gap = a[n - 1].trail.as_str();
    let (first, last) = (word_of(&a[0].core), word_of(&a[n - 1].core));
    if english {
        if !gap.is_empty() && (gap != "," || !is(COMMA_STUTTER, &last)) {
            return false;
        }
        // a phrase counts when it opens on a small word; "round and round and round" is said on purpose
        let before = i.checked_sub(1).map(|p| word_of(&tokens[p].core)).unwrap_or_default();
        return is(STUTTER, &first) && (n == 1 || (before != last && !is(LISTING, &last)));
    }
    // other languages: no word list to lean on, so only plain stutters with nothing between
    gap.is_empty()
        && (n > 1
            || tokens
                .get(i + 2)
                .is_some_and(|t| word_of(&t.core) == first && tokens[i + 1].trail.is_empty() && t.lead.is_empty()))
}

/// The word at `k` is said once more straight after it.
fn again_after(tokens: &[Token], k: usize, english: bool) -> bool {
    let (Some(t), Some(next)) = (tokens.get(k), tokens.get(k + 1)) else { return false };
    let w = word_of(&t.core);
    word_of(&next.core) == w
        && (t.trail.is_empty() || (english && t.trail == "," && is(COMMA_STUTTER, &w)))
        && next.lead.is_empty()
        && !next.quoted
        && (!capitalized(&next.core) || is_i(&next.core))
}

fn collapse_repeats(mut out: Vec<Token>, english: bool) -> Vec<Token> {
    let mut i = 0;
    while i < out.len() {
        let Some(n) = [3, 2, 1].into_iter().find(|&n| repeat_at(&out, i, n, english)) else {
            i += 1;
            continue;
        };
        let mut copies = n;
        if n == 1 {
            while again_after(&out, i + copies, english) {
                copies += 1;
            }
        }
        let gone = out[i].clone();
        out.drain(i..i + copies);
        let kept = &mut out[i];
        kept.lead.insert_str(0, &gone.lead);
        if capitalized(&gone.core) && starts_lower(&kept.core) {
            capitalize(kept);
        }
    }
    out
}

/// One line read clean: fillers out (English only), stutters said once. Empty when it was all filler.
pub fn clean_line(text: &str, english: bool) -> String {
    let tokens = tokenize(text);
    if tokens.is_empty() {
        return text.to_string();
    }
    let tokens = if english { drop_fillers(&tokens) } else { tokens };
    untokenize(&collapse_repeats(tokens, english))
}

/// A dictation read clean before it is typed. `language` is the one its speech model listens for.
///
/// Bangla and Hindi stay word for word: saying a word twice is ordinary grammar there (আস্তে আস্তে, বড় বড়, धीरे धीरे),
/// so removing repeats needs rules of their own.
/// A text in English and Bangla or Hindi, each stretch of words cleaned in its own language: "Uh let's push it.
/// কারণ আহ টেস্টিং" becomes "Let's push it. কারণ টেস্টিং".
fn in_stretches(text: &str) -> String {
    let latin =
        |word: &str| !has_bangla(word) && !has_devanagari(word) && word.chars().any(|c| c.is_ascii_alphabetic());
    let mut stretches: Vec<(bool, Vec<&str>)> = Vec::new();
    for word in text.split_whitespace() {
        // a word of only marks goes with the stretch it follows
        let kind = if word.chars().any(char::is_alphanumeric) { Some(latin(word)) } else { None };
        match (stretches.last_mut(), kind) {
            (Some(last), None) => last.1.push(word),
            (Some(last), Some(kind)) if last.0 == kind => last.1.push(word),
            (_, kind) => stretches.push((kind.unwrap_or(false), vec![word])),
        }
    }
    stretches
        .into_iter()
        .map(|(latin, words)| {
            let stretch = words.join(" ");
            clean_stretch(&stretch, if latin { Language::English } else { Language::Bangla })
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` as typed after `before`, the character before the cursor: with a space between when they would touch, as one
/// dictation after another does ("…গেল।" then "কালকে…"). None before: the start of a box, nothing to keep apart.
pub fn after(before: Option<char>, text: &str) -> String {
    let opens = |c: char| c.is_whitespace() || "([{“‘\"'/-–—".contains(c);
    let closes = |c: char| c.is_whitespace() || ".,!?;:)]}”’…।%".contains(c);
    match (before, text.chars().next()) {
        (Some(b), Some(t)) if !opens(b) && !closes(t) => format!(" {text}"),
        _ => text.to_string(),
    }
}

/// `text` as typed between `before`, what's just before the cursor (two characters will do), and `next`, the character
/// after it: a space in front where it would touch the word before, as [`after`] does, telling a closing straight quote
/// (`"hello"`, `students'`) from an opening one; and a space behind where it would touch the word after.
pub fn between(before: &str, next: Option<char>, text: &str) -> String {
    let mut back = before.chars().rev();
    let last = back.next();
    // a straight quote just after a letter closes what was quoted
    let closing_quote = matches!(last, Some('"' | '\'')) && back.next().is_some_and(char::is_alphanumeric);
    let mut typed = if closing_quote { after(Some('x'), text) } else { after(last, text) };
    let touches = |c: char| !c.is_whitespace() && !".,!?;:)]}”’…।%\"'".contains(c);
    if next.is_some_and(touches) && typed.ends_with(|c: char| !c.is_whitespace()) {
        typed.push(' ');
    }
    typed
}

/// Bangla without its fillers, and with endings joined to their words: "আহ তুমি ফাইল টা" becomes "তুমি ফাইলটা". An
/// ending after an English word keeps its space ("meeting টা"), as people write it.
fn tidy_bangla(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let mut words: Vec<String> = Vec::new();
            for word in line.split_whitespace() {
                if BANGLA_FILLERS.contains(&word) {
                    continue;
                }
                if BANGLA_ENDINGS.contains(&word)
                    && let Some(before) = words.last_mut()
                    && before.chars().last().is_some_and(|c| has_bangla(&c.to_string()))
                {
                    before.push_str(word);
                    continue;
                }
                words.push(word.to_string());
            }
            words.join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn clean_spoken(text: &str, language: Language) -> String {
    // read in pieces, each in its own language: each stretch is cleaned in its own
    if (has_bangla(text) || has_devanagari(text)) && text.chars().any(|c| c.is_ascii_alphabetic()) {
        return in_stretches(text);
    }
    clean_stretch(text, language)
}

/// The same for what isn't divided further. A word can have letters of both, like "app-টা": it's as Bangla or Hindi here,
/// as dividing it again would never end.
fn clean_stretch(text: &str, language: Language) -> String {
    // amounts in digits once the endings are on their words: "পাঁচ টা" is "পাঁচটা", and stays said
    if has_bangla(text) {
        return in_digits(&tidy_bangla(&repair_indic(text)));
    }
    if has_devanagari(text) {
        return in_digits(&repair_indic(text));
    }
    let english = language == Language::English || looks_english(text);
    // a line with nothing to take out stays exactly as it was: its spacing is the speaker's
    text.split('\n')
        .map(|line| {
            let clean = clean_line(line, english);
            let unchanged = clean == line.split_whitespace().collect::<Vec<_>>().join(" ");
            if unchanged { line.to_string() } else { clean }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether the text reads as English: a fifth of its words are the language's most common ones.
pub fn looks_english(text: &str) -> bool {
    let text = word_of(text);
    let (mut words, mut common) = (0usize, 0usize);
    for w in text.split(|c: char| !c.is_alphabetic() && c != '\'').filter(|w| !w.is_empty()) {
        words += 1;
        common += usize::from(is(ENGLISH, w));
    }
    words > 0 && common * 5 >= words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_in_two_alphabets_is_cleaned_and_ends() {
        let both = "Send it to the app-টা today";
        assert_eq!(clean_spoken(both, Language::English), both);
        assert_eq!(clean_spoken("app-টা", Language::Bangla), "app-টা");
        assert_eq!(clean_spoken("app-को खोलो", Language::Hindi), "app-को खोलो");
        // whatever stands beside whatever: that each comes back at all is the test
        let parts =
            ["app-টা", "appকে", "को-app", "Zoomে", "টা", "ঠিক", "ठीक", "okay", "um", "2027", "২০", "é", "—", "।", "a।"];
        for a in parts {
            for b in parts {
                for c in parts {
                    for language in Language::ALL {
                        clean_spoken(&format!("{a} {b} {c}"), language);
                    }
                }
            }
        }
    }

    #[test]
    fn a_dictation_is_spaced_from_the_words_on_both_sides_of_the_cursor() {
        assert_eq!(between("", Some('W'), "Quick update."), "Quick update. ", "before what's there");
        assert_eq!(between("e ", Some('w'), "quick"), "quick ");
        assert_eq!(between("lo", None, "and then"), " and then");
        assert_eq!(between("o\"", None, "and then"), " and then", "after a closing quote");
        assert_eq!(between("s'", None, "books"), " books");
        assert_eq!(between(" \"", None, "hello"), "hello", "after an opening quote");
        assert_eq!(between("", Some('.'), "the end"), "the end", "before a full stop");
        assert_eq!(between("", Some(' '), "first"), "first");
        assert_eq!(between("।", Some('ক'), "আমি যাব"), " আমি যাব ");
    }

    #[test]
    fn each_language_in_a_mixed_dictation_is_cleaned_in_its_own() {
        assert_eq!(
            clean_spoken("Uh let's push the release to Friday. কারণ আহ টেস্টিং টা এখনো শেষ হয়নি", Language::English),
            "Let's push the release to Friday. কারণ টেস্টিংটা এখনো শেষ হয়নি"
        );
        assert_eq!(clean_spoken("um okay यार ये बग", Language::Hindi), "okay यार ये बग");
    }

    #[test]
    fn bangla_endings_join_their_words_and_fillers_go() {
        assert_eq!(
            clean_spoken("আহ তুমি কি আমাকে ফাইল টা আবার পাঠাতে পারবে", Language::Bangla),
            "তুমি কি আমাকে ফাইলটা আবার পাঠাতে পারবে"
        );
        assert_eq!(clean_spoken("ভাই meeting টা কি", Language::Bangla), "ভাই meeting টা কি", "after English, as written");
        assert_eq!(clean_spoken("ছেলে দের বই গুলো", Language::Bangla), "ছেলেদের বইগুলো");
        assert_eq!(clean_spoken("উপাদান গুলির মধ্যে ফাইল টার নাম", Language::Bangla), "উপাদানগুলির মধ্যে ফাইলটার নাম");
        assert_eq!(clean_spoken("টা দিয়ে শুরু", Language::Bangla), "টা দিয়ে শুরু", "nothing before it to join");
        assert_eq!(clean_spoken("টাকাটা পেলে জানিও", Language::Bangla), "টাকাটা পেলে জানিও");
    }

    #[test]
    fn amounts_said_in_bangla_or_hindi_are_typed_in_digits() {
        assert_eq!(clean_spoken("আহ দুই হাজার পাঁচশো টাকা পাঠাও", Language::Bangla), "২৫০০ টাকা পাঠাও");
        assert_eq!(clean_spoken("পাঁচ টা বাজে, একটু দাঁড়াও", Language::Bangla), "পাঁচটা বাজে, একটু দাঁড়াও");
        assert_eq!(clean_spoken("এক হাজার টা দাও", Language::Bangla), "এক হাজারটা দাও", "a count stays said");
        assert_eq!(clean_spoken("मुझे दो हज़ार रुपये दो", Language::Hindi), "मुझे 2000 रुपये दो");
        assert_eq!(
            clean_spoken("Um the budget is दो लाख पचास हज़ार रुपये", Language::English),
            "The budget is 250000 रुपये"
        );
        assert_eq!(
            clean_spoken("Send it today. আমার তিন হাজার টাকা লাগবে", Language::English),
            "Send it today. আমার ৩০০০ টাকা লাগবে"
        );
    }

    #[test]
    fn one_dictation_after_another_gets_a_space() {
        assert_eq!(after(Some('ে'), "কালকে সকাল"), " কালকে সকাল");
        assert_eq!(after(Some('.'), "Claude"), " Claude");
        assert_eq!(after(Some('।'), "मुझे"), " मुझे");
        assert_eq!(after(None, "Hello"), "Hello", "the start of a box");
        assert_eq!(after(Some(' '), "Hello"), "Hello");
        assert_eq!(after(Some('\n'), "Hello"), "Hello", "a new line");
        assert_eq!(after(Some('('), "Hello"), "Hello");
        assert_eq!(after(Some('o'), ", and then"), ", and then", "punctuation sits on the word before");
    }

    #[track_caller]
    fn en(said: &str, typed: &str) {
        assert_eq!(clean_line(said, true), typed);
    }

    #[test]
    fn fillers_go_with_their_commas() {
        en("I'm just uh I'm going to bake it later for um", "I'm just I'm going to bake it later for");
        en("Sure, um, we can water the plants.", "Sure, we can water the plants.");
        en("Um, but the bus leaves at noon.", "But the bus leaves at noon.");
        en("Erm hmm, okay.", "Okay.");
        en("Uhhh, the plan is ehh fine, mh.", "The plan is fine.");
        en("We don't need, uh, another chair.", "We don't need another chair.");
        en("Um.", "");
        en("Uh, um...", "");
    }

    #[test]
    fn a_filler_hands_back_the_end_of_the_sentence() {
        en("That was the picnic, uh.", "That was the picnic.");
        en("So um. We paint the fence.", "So. We paint the fence.");
    }

    #[test]
    fn mm_hmm_stays_when_it_is_an_answer() {
        en("Mm-hmm, that works for me.", "That works for me.");
        en("Mm-hmm.", "Mm-hmm.");
        en("Is that the whole team? Mm-hmm.", "Is that the whole team? Mm-hmm.");
        en("- So is that everyone, right? - Mm-hmm.", "- So is that everyone, right? - Mm-hmm.");
    }

    #[test]
    fn you_know_goes_only_as_an_aside() {
        en("You know, the soup was fine.", "The soup was fine.");
        en("The soup was, you know, fine.", "The soup was fine.");
        en("Sure, you know, the dog sleeps.", "Sure, the dog sleeps.");
        en("After lunch, you know, we left.", "After lunch, we left.");
        en("It is the garden, you know? So yes.", "It is the garden. So yes.");
        for s in ["Do you know, the baker on the corner?", "You know what I mean.", "I think you know the answer."] {
            en(s, s);
        }
    }

    #[test]
    fn like_goes_only_as_an_aside() {
        en("And, like, the kettle was red.", "And the kettle was red.");
        en("Like, I was so confused.", "I was so confused.");
        for s in [
            "It looks like rain.",
            "I like, honestly, both.",
            "It's like, 5 of them.",
            "Like, five of them.",
            "And he was, like, wow.",
            "like, wow, look at that.",
        ] {
            en(s, s);
        }
    }

    #[test]
    fn stutters_are_said_once() {
        en("I I think it rains.", "I think it rains.");
        en("The the kettle is cold.", "The kettle is cold.");
        en("we we we baked it", "we baked it");
        en("I'm I'm reading both.", "I'm reading both.");
        en("it was in the in the shed", "it was in the shed");
        en("I think I think we can.", "I think we can.");
        en("my uh my bike", "my bike");
        en("No, no, no.", "No.");
        en("no no no", "no");
        en("I don't don't know.", "I don't know.");
    }

    #[test]
    fn meaning_is_never_touched() {
        for s in [
            "I don't know.",
            "It is not not true.",
            "I think that that works.",
            "They had had enough.",
            "What it is is a puzzle.",
            "When you paint it, it dries.",
            "Look at this, this is new.",
            "Ask where they are, are they home?",
            "We walked over to the shop next to to buy bread.",
            "Steps 1 1 2 3.",
            "one one two",
            "Pip, Pip is the cat.",
            "That is really, really good.",
            "Bad, bad weather.",
            "It rolls over and over and stops.",
            "It spins round and round and round.",
            "We need this and this and this.",
            "Uh oh. The milk is gone.",
            "She said \"um, I I don't know\" and left.",
            "We planted the tomatoes, so you can pick them on Sunday.",
        ] {
            en(s, s);
        }
    }

    #[test]
    fn other_languages_lose_only_clear_stutters() {
        assert_eq!(clean_line("Um, das ist gut.", false), "Um, das ist gut.");
        assert_eq!(clean_line("ich ich ich glaube", false), "ich glaube");
        assert_eq!(clean_line("in der in der Stadt", false), "in der Stadt");
        assert_eq!(clean_line("Das, das ich meine", false), "Das, das ich meine");
        assert_eq!(clean_line("die die", false), "die die");
    }

    #[test]
    fn a_dictation_keeps_its_own_spacing_and_lines() {
        let kept = "First line,  two spaces.\nSecond line.";
        assert_eq!(clean_spoken(kept, Language::English), kept);
        assert_eq!(
            clean_spoken("Um, first line.\n\nSecond uh line.", Language::English),
            "First line.\n\nSecond line."
        );
        assert_eq!(clean_spoken("Um, sounds good.", Language::English), "Sounds good.");
    }

    #[test]
    fn bangla_stays_word_for_word() {
        for s in ["আস্তে আস্তে যাও।", "বড় বড় গাছ, না না না।", "আমি, আমি লিখছি।"]
        {
            assert_eq!(clean_spoken(s, Language::Bangla), s);
        }
    }

    #[test]
    fn hindi_stays_word_for_word() {
        for s in ["धीरे धीरे चलो", "जल्दी जल्दी आओ, हाँ हाँ।", "मैं मैं लिख रहा हूँ"]
        {
            assert_eq!(clean_spoken(s, Language::Hindi), s);
        }
    }

    #[test]
    fn bangla_vowel_signs_are_part_of_the_word() {
        let t = &tokenize("(আমি)।")[0];
        assert_eq!((t.lead.as_str(), t.core.as_str(), t.trail.as_str()), ("(", "আমি", ")।"));
    }

    #[test]
    fn tells_english_from_other_languages() {
        assert!(looks_english("So I think we should take the train and then see what they say."));
        assert!(!looks_english("Ich glaube, wir sollten heute noch mit dem Zug fahren."));
        assert!(!looks_english("Creo que deberíamos tomar el tren hoy y luego ver qué dicen."));
    }
}
