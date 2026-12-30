// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Amounts said in Bangla or Hindi, written in digits: "দুই হাজার পাঁচশো টাকা" is "২৫০০ টাকা", and "दो हज़ार पाँच सौ
//! रुपये" is "2500 रुपये" ("2500 rupye" in English letters). Bangla gets its own digits; Hindi the ones most Hindi is
//! written with today, which English letters keep too.
//!
//! Careful on purpose, as only a number that is plainly an amount changes: a word for hundred, thousand, lakh or crore
//! (শো, হাজার, লাখ, কোটি; सौ, हज़ार, लाख, करोड़) with a number before it, the bigger ones first. A number alone stays as
//! said ("পাঁচ মিনিট", "दो दिन"), and so does any phrase that isn't plainly one amount: two numbers in a row ("দুই তিন
//! হাজার", two or three thousand), half and quarter words beside it (সাড়ে, দেড়, ढाई), a hundred without a number
//! ("হাজার হাজার মানুষ"), or a number word with an ending ("পাঁচশোটা", "हज़ारों"). Words that only start like numbers
//! (একটু, একজন, এক্ষুনি) are other words.

use crate::lang::is_word_char;
use crate::roman::decomposed;
use std::collections::HashMap;
use std::sync::OnceLock;

/// The numbers one to ninety-nine, each its own word in both languages, with the spellings in use.
const BANGLA_UNITS: [&[&str]; 99] = [
    &["এক"],
    &["দুই"],
    &["তিন"],
    &["চার"],
    &["পাঁচ"],
    &["ছয়"],
    &["সাত"],
    &["আট"],
    &["নয়"],
    &["দশ"],
    &["এগারো", "এগার"],
    &["বারো"],
    &["তেরো"],
    &["চোদ্দ", "চৌদ্দ", "চোদ্দো"],
    &["পনেরো", "পনের"],
    &["ষোলো", "ষোল"],
    &["সতেরো", "সতের"],
    &["আঠারো", "আঠার"],
    &["উনিশ"],
    &["বিশ", "কুড়ি"],
    &["একুশ"],
    &["বাইশ"],
    &["তেইশ"],
    &["চব্বিশ"],
    &["পঁচিশ"],
    &["ছাব্বিশ"],
    &["সাতাশ"],
    &["আঠাশ"],
    &["ঊনত্রিশ", "উনত্রিশ"],
    &["ত্রিশ", "তিরিশ"],
    &["একত্রিশ"],
    &["বত্রিশ"],
    &["তেত্রিশ"],
    &["চৌত্রিশ"],
    &["পঁয়ত্রিশ"],
    &["ছত্রিশ"],
    &["সাঁইত্রিশ"],
    &["আটত্রিশ"],
    &["ঊনচল্লিশ", "উনচল্লিশ"],
    &["চল্লিশ"],
    &["একচল্লিশ"],
    &["বিয়াল্লিশ"],
    &["তেতাল্লিশ"],
    &["চুয়াল্লিশ"],
    &["পঁয়তাল্লিশ"],
    &["ছেচল্লিশ"],
    &["সাতচল্লিশ"],
    &["আটচল্লিশ"],
    &["ঊনপঞ্চাশ", "উনপঞ্চাশ"],
    &["পঞ্চাশ"],
    &["একান্ন"],
    &["বাহান্ন", "বায়ান্ন"],
    &["তিপ্পান্ন"],
    &["চুয়ান্ন"],
    &["পঞ্চান্ন"],
    &["ছাপ্পান্ন"],
    &["সাতান্ন"],
    &["আটান্ন"],
    &["ঊনষাট", "উনষাট"],
    &["ষাট"],
    &["একষট্টি"],
    &["বাষট্টি"],
    &["তেষট্টি"],
    &["চৌষট্টি"],
    &["পঁয়ষট্টি"],
    &["ছেষট্টি"],
    &["সাতষট্টি"],
    &["আটষট্টি"],
    &["ঊনসত্তর", "উনসত্তর"],
    &["সত্তর"],
    &["একাত্তর"],
    &["বাহাত্তর"],
    &["তিয়াত্তর"],
    &["চুয়াত্তর"],
    &["পঁচাত্তর"],
    &["ছিয়াত্তর"],
    &["সাতাত্তর"],
    &["আটাত্তর"],
    &["ঊনআশি", "উনআশি", "উনাশি"],
    &["আশি"],
    &["একাশি"],
    &["বিরাশি"],
    &["তিরাশি"],
    &["চুরাশি"],
    &["পঁচাশি"],
    &["ছিয়াশি"],
    &["সাতাশি"],
    &["অষ্টাশি"],
    &["ঊননব্বই", "উননব্বই"],
    &["নব্বই"],
    &["একানব্বই"],
    &["বিরানব্বই"],
    &["তিরানব্বই"],
    &["চুরানব্বই"],
    &["পঁচানব্বই"],
    &["ছিয়ানব্বই"],
    &["সাতানব্বই"],
    &["আটানব্বই"],
    &["নিরানব্বই"],
];
const HINDI_UNITS: [&[&str]; 99] = [
    &["एक"],
    &["दो"],
    &["तीन"],
    &["चार"],
    &["पाँच", "पांच"],
    &["छह", "छः"],
    &["सात"],
    &["आठ"],
    &["नौ"],
    &["दस"],
    &["ग्यारह"],
    &["बारह"],
    &["तेरह"],
    &["चौदह"],
    &["पंद्रह", "पन्द्रह"],
    &["सोलह"],
    &["सत्रह"],
    &["अठारह"],
    &["उन्नीस"],
    &["बीस"],
    &["इक्कीस"],
    &["बाईस"],
    &["तेईस"],
    &["चौबीस"],
    &["पच्चीस"],
    &["छब्बीस"],
    &["सत्ताईस"],
    &["अट्ठाईस", "अठ्ठाईस", "अठाईस"],
    &["उनतीस", "उन्तीस"],
    &["तीस"],
    &["इकतीस", "इकत्तीस"],
    &["बत्तीस"],
    &["तैंतीस", "तेंतीस"],
    &["चौंतीस"],
    &["पैंतीस"],
    &["छत्तीस"],
    &["सैंतीस"],
    &["अड़तीस"],
    &["उनतालीस", "उन्तालीस"],
    &["चालीस"],
    &["इकतालीस"],
    &["बयालीस", "बियालीस"],
    &["तैंतालीस", "तेंतालीस"],
    &["चवालीस", "चौवालीस"],
    &["पैंतालीस"],
    &["छियालीस"],
    &["सैंतालीस"],
    &["अड़तालीस"],
    &["उनचास"],
    &["पचास"],
    &["इक्यावन"],
    &["बावन"],
    &["तिरपन", "तिरेपन"],
    &["चौवन", "चव्वन"],
    &["पचपन"],
    &["छप्पन"],
    &["सत्तावन"],
    &["अट्ठावन", "अठावन"],
    &["उनसठ"],
    &["साठ"],
    &["इकसठ"],
    &["बासठ"],
    &["तिरसठ"],
    &["चौंसठ"],
    &["पैंसठ"],
    &["छियासठ"],
    &["सड़सठ", "सरसठ"],
    &["अड़सठ"],
    &["उनहत्तर"],
    &["सत्तर"],
    &["इकहत्तर"],
    &["बहत्तर"],
    &["तिहत्तर"],
    &["चौहत्तर"],
    &["पचहत्तर"],
    &["छिहत्तर"],
    &["सतहत्तर"],
    &["अठहत्तर"],
    &["उन्यासी", "उनासी"],
    &["अस्सी"],
    &["इक्यासी"],
    &["बयासी"],
    &["तिरासी"],
    &["चौरासी"],
    &["पचासी"],
    &["छियासी"],
    &["सत्तासी"],
    &["अट्ठासी"],
    &["नवासी"],
    &["नब्बे"],
    &["इक्यानवे"],
    &["बानवे"],
    &["तिरानवे"],
    &["चौरानवे"],
    &["पचानवे"],
    &["छियानवे"],
    &["सत्तानवे"],
    &["अट्ठानवे"],
    &["निन्यानवे"],
];
/// The words that multiply the number before them.
const BANGLA_TIMES: [(&str, u64); 7] =
    [("শো", 100), ("শ", 100), ("শত", 100), ("হাজার", 1000), ("লাখ", 100_000), ("লক্ষ", 100_000), ("কোটি", 10_000_000)];
const HINDI_TIMES: [(&str, u64); 4] = [("सौ", 100), ("हज़ार", 1000), ("लाख", 100_000), ("करोड़", 10_000_000)];
/// Bangla also writes hundreds as one word ("পাঁচশো", "উনিশশো"), sometimes with a short number before ("দুশো").
const BANGLA_HUNDRED_ENDS: [&str; 3] = ["শো", "শত", "শ"];
const BANGLA_SHORT: [(&str, u64); 2] = [("দু", 2), ("ছ", 6)];
/// Half and quarter words: "সাড়ে পাঁচ হাজার" is 5500, which this doesn't work out, so a phrase beside one stays.
const BANGLA_PARTS: [&str; 5] = ["সাড়ে", "দেড়", "আড়াই", "পৌনে", "সোয়া"];
const HINDI_PARTS: [&str; 5] = ["साढ़े", "डेढ़", "ढाई", "सवा", "पौने"];
/// Endings a number word takes ("পাঁচশোটা", "হাজারের", "हज़ारों", "दोनों"): it is then a word of its own.
const BANGLA_ENDINGS: [&str; 19] =
    ["টা", "টি", "টো", "টার", "টির", "টাকে", "জন", "খানা", "খানেক", "এর", "ের", "র", "ে", "তে", "ও", "ই", "শো", "শত", "শ"];
const HINDI_ENDINGS: [&str; 6] = ["ों", "ो", "वां", "वें", "वीं", "नों"];
/// Numbers that are everyday words too: নয় is "not" as well as nine, दो "give" as well as two. Last in a phrase,
/// after a hundred or a thousand, either may be ("এটা দুই হাজার নয়", it isn't two thousand; "पाँच सौ दो", give five
/// hundred), so that phrase stays as said. First, before one, it's the number ("নয় হাজার টাকা").
const ALSO_WORDS: [&str; 2] = ["নয়", "दो"];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Word {
    /// One to ninety-nine.
    Number(u64),
    /// A hundred, thousand, lakh or crore, times the number before it.
    Times(u64),
    /// Hundreds as one word: "পাঁচশো" is 5.
    Hundreds(u64),
}

#[derive(Clone, Copy, PartialEq)]
enum Script {
    Bangla,
    Hindi,
}

/// The same word however it was written: letters with a dot as two characters, then without the dot (हज़ार and हजार),
/// the moon-dot as Hindi's dot (पाँच and पांच), and Bangla's moon-dot left out, as often missed (পাঁচ and পাচ).
fn same(word: &str) -> String {
    decomposed(word)
        .chars()
        .filter(|c| !matches!(c, '\u{093C}' | '\u{09BC}' | '\u{0981}' | '\u{200C}' | '\u{200D}'))
        .map(|c| if c == '\u{0901}' { '\u{0902}' } else { c })
        .collect()
}

struct Table {
    words: HashMap<String, Word>,
    /// Bangla's hundreds as one word: the number before "শো" or its like.
    short: HashMap<String, u64>,
    parts: Vec<String>,
    endings: Vec<&'static str>,
}

fn table(script: Script) -> &'static Table {
    static BANGLA: OnceLock<Table> = OnceLock::new();
    static HINDI: OnceLock<Table> = OnceLock::new();
    let build = |units: &[&[&str]; 99], times: &[(&str, u64)], parts: &[&str], endings: &[&'static str]| {
        let mut words = HashMap::new();
        for (n, spellings) in (1..).zip(units) {
            for spelling in *spellings {
                words.insert(same(spelling), Word::Number(n));
            }
        }
        for (word, times) in times {
            words.insert(same(word), Word::Times(*times));
        }
        Table {
            words,
            short: HashMap::new(),
            parts: parts.iter().map(|p| same(p)).collect(),
            endings: endings.iter().map(|e| e.trim()).collect(),
        }
    };
    match script {
        Script::Bangla => BANGLA.get_or_init(|| {
            let mut table = build(&BANGLA_UNITS, &BANGLA_TIMES, &BANGLA_PARTS, &BANGLA_ENDINGS);
            table.short = BANGLA_SHORT.iter().map(|(w, n)| (same(w), *n)).collect();
            table
        }),
        Script::Hindi => HINDI.get_or_init(|| build(&HINDI_UNITS, &HINDI_TIMES, &HINDI_PARTS, &HINDI_ENDINGS)),
    }
}

fn script_of(word: &str) -> Option<Script> {
    let first = word.chars().next()?;
    match first {
        '\u{0980}'..='\u{09FF}' => Some(Script::Bangla),
        '\u{0900}'..='\u{097F}' => Some(Script::Hindi),
        _ => None,
    }
}

/// What a number word is worth, if it is one.
fn number_word(word: &str) -> Option<Word> {
    let script = script_of(word)?;
    let table = table(script);
    let word = same(word);
    if let Some(found) = table.words.get(&word) {
        return Some(*found);
    }
    // "পাঁচশো": the numbers are looked at first, as দশ and বিশ end the same way
    if script == Script::Bangla {
        for end in BANGLA_HUNDRED_ENDS {
            let Some(before) = word.strip_suffix(&same(end)).filter(|b| !b.is_empty()) else { continue };
            if let Some(Word::Number(n)) = table.words.get(before) {
                return Some(Word::Hundreds(*n));
            }
            if let Some(n) = table.short.get(before) {
                return Some(Word::Hundreds(*n));
            }
        }
    }
    None
}

/// A number word with an ending, or a half or quarter word: beside one, a phrase is left as said.
fn number_like(word: &str) -> bool {
    let Some(script) = script_of(word) else { return false };
    let table = table(script);
    let bare = same(word);
    let is_part = |w: &str| table.parts.iter().any(|p| p == w);
    number_word(word).is_some()
        || is_part(&bare)
        || table.endings.iter().any(|ending| {
            bare.strip_suffix(&same(ending)).is_some_and(|before| {
                !before.is_empty()
                    && (is_part(before) || number_word(before).is_some() || table.short.contains_key(before))
            })
        })
}

/// The amount a run of number words says, if it says one plainly: bigger multipliers first, each with a number before
/// it, and at least one of them.
fn amount(run: &[Word]) -> Option<u64> {
    let (mut total, mut number, mut below, mut multiplied) = (0u64, None::<u64>, u64::MAX, false);
    for word in run {
        match *word {
            Word::Number(n) => {
                // "দুই তিন": two or three, not a number
                if number.is_some() {
                    return None;
                }
                number = Some(n);
            }
            // a hundreds word of more than nine only starts a number: "উনিশশো একাত্তর", 1971
            Word::Hundreds(n) if number.is_none() && below > 100 && (n < 10 || total == 0) => {
                total += n * 100;
                below = 100;
                multiplied = true;
            }
            Word::Times(times) if times < below => {
                let n = number.take()?;
                // "उन्नीस सौ", 1900, starts a number too
                if times == 100 && n >= 10 && total > 0 {
                    return None;
                }
                total = total.checked_add(n.checked_mul(times)?)?;
                below = times;
                multiplied = true;
            }
            _ => return None,
        }
    }
    multiplied.then(|| total + number.unwrap_or(0))
}

fn digits(n: u64, script: Script) -> String {
    let plain = n.to_string();
    match script {
        Script::Hindi => plain,
        Script::Bangla => plain.chars().map(|c| char::from_u32(c as u32 - '0' as u32 + 0x09E6).unwrap_or(c)).collect(),
    }
}

/// `text` with each amount said in Bangla or Hindi words in digits. Exactly as it was when there's none.
pub fn in_digits(text: &str) -> String {
    // each word with the space after it, and its lead and trail apart
    struct Piece<'a> {
        lead: &'a str,
        core: &'a str,
        trail: &'a str,
        space: &'a str,
    }
    let mut pieces: Vec<Piece> = Vec::new();
    let mut rest = text;
    let start = rest.len() - rest.trim_start().len();
    let opening = &rest[..start];
    rest = &rest[start..];
    while !rest.is_empty() {
        let word_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let (raw, after) = rest.split_at(word_end);
        let space_end = after.find(|c: char| !c.is_whitespace()).unwrap_or(after.len());
        let from = raw.find(is_word_char).unwrap_or(raw.len());
        let to = raw.char_indices().rev().find(|(_, c)| is_word_char(*c)).map_or(from, |(i, c)| i + c.len_utf8());
        pieces.push(Piece { lead: &raw[..from], core: &raw[from..to], trail: &raw[to..], space: &after[..space_end] });
        rest = &after[space_end..];
    }
    let words: Vec<Option<Word>> = pieces.iter().map(|p| number_word(p.core)).collect();
    let mut out = String::from(opening);
    let mut changed = false;
    let mut i = 0;
    while i < pieces.len() {
        if words[i].is_none() {
            out.push_str(pieces[i].lead);
            out.push_str(pieces[i].core);
            out.push_str(pieces[i].trail);
            out.push_str(pieces[i].space);
            i += 1;
            continue;
        }
        // a run of number words, none set apart by a mark
        let mut end = i + 1;
        while end < pieces.len()
            && words[end].is_some()
            && pieces[end - 1].trail.is_empty()
            && pieces[end].lead.is_empty()
        {
            end += 1;
        }
        let run: Vec<Word> = words[i..end].iter().flatten().copied().collect();
        let beside = |k: Option<usize>| k.and_then(|k| pieces.get(k)).is_some_and(|p| number_like(p.core));
        let ends_on_a_word = end - i > 1 && ALSO_WORDS.iter().any(|w| same(w) == same(pieces[end - 1].core));
        let found = if beside(i.checked_sub(1)) || beside(Some(end)) || ends_on_a_word { None } else { amount(&run) };
        match (found, script_of(pieces[i].core)) {
            (Some(n), Some(script)) => {
                out.push_str(pieces[i].lead);
                out.push_str(&digits(n, script));
                out.push_str(pieces[end - 1].trail);
                out.push_str(pieces[end - 1].space);
                changed = true;
            }
            _ => {
                for p in &pieces[i..end] {
                    out.push_str(p.lead);
                    out.push_str(p.core);
                    out.push_str(p.trail);
                    out.push_str(p.space);
                }
            }
        }
        i = end;
    }
    if changed { out } else { text.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bangla_amounts_in_bangla_digits() {
        for (said, typed) in [
            ("দুই হাজার পাঁচশো টাকা লাগবে", "২৫০০ টাকা লাগবে"),
            ("এক লাখ পঁচিশ হাজার", "১২৫০০০"),
            ("পাঁচ কোটি টাকার কাজ", "৫০০০০০০০ টাকার কাজ"),
            ("দুশো টাকা দাও", "২০০ টাকা দাও"),
            ("পাঁচ শো জন", "৫০০ জন"),
            ("উনিশশো একাত্তর সালে", "১৯৭১ সালে"),
            ("দুই হাজার চব্বিশ সালে।", "২০২৪ সালে।"),
            ("এক হাজার এক রাত", "১০০১ রাত"),
            ("পাচ হাজার টাকা", "৫০০০ টাকা"),
            ("পঁচিশশো টাকা", "২৫০০ টাকা"),
            ("নয় হাজার টাকা", "৯০০০ টাকা"),
            ("দুই হাজার নয়শো", "২৯০০"),
        ] {
            assert_eq!(in_digits(said), typed, "{said}");
        }
    }

    #[test]
    fn hindi_amounts_in_digits() {
        for (said, typed) in [
            ("दो हज़ार पाँच सौ रुपये दो", "2500 रुपये दो"),
            ("दो हजार पांच सौ", "2500"),
            ("तीन लाख पचास हज़ार", "350000"),
            ("दस करोड़ का बजट", "100000000 का बजट"),
            ("उन्नीस सौ सैंतालीस में", "1947 में"),
            ("सात सौ", "700"),
            ("दो सौ दो रुपये", "दो सौ दो रुपये"),
            ("दो हज़ार रुपये दो", "2000 रुपये दो"),
        ] {
            assert_eq!(in_digits(said), typed, "{said}");
        }
    }

    #[test]
    fn numbers_said_any_other_way_stay_as_said() {
        for s in [
            // alone, or with an ending
            "পাঁচটা বাজে",
            "আমার দুই মিনিট লাগবে",
            "পঁচিশ জন এসেছিল",
            "এটা ঠিক নয়",
            "একটু দাঁড়াও, একজন আসছে, এক্ষুনি",
            "দুই হাজারের বেশি",
            "দুই হাজার পাঁচশোটা",
            "হাজার হাজার মানুষ",
            "টিভি শো দেখছি",
            "শত শত লোক",
            "লাখ লাখ টাকা",
            // beside another number, even across a comma
            "তিন হাজার, চার হাজার",
            // two numbers together, or a half beside
            "দুই তিন হাজার টাকা",
            "দশ বিশ হাজার",
            "সাড়ে পাঁচ হাজার",
            "দেড় হাজার",
            "আড়াই লাখ",
            "দেড়শো টাকা",
            "দুই হাজার দেড়শো",
            // big then bigger
            "পাঁচশো হাজার",
            "দুই হাজার তিন লাখ",
            "এটা দুই হাজার নয়",
            "দুই হাজার নয় সালে",
            "मुझे दो",
            "मुझे पाँच सौ दो",
            "मुझे दो हज़ार दो",
            "दो दिन बाद",
            "एक बार",
            "हज़ारों लोग",
            "दोनों हज़ार",
            "साढ़े तीन सौ",
            "डेढ़ लाख",
            "सौ बात की एक बात",
            "दो-चार हज़ार",
            "दस बीस हज़ार",
            "no numbers here",
            "",
        ] {
            assert_eq!(in_digits(s), s, "{s}");
        }
    }

    #[test]
    fn spacing_is_kept() {
        assert_eq!(in_digits("  দুই  হাজার\tটাকা\n"), "  ২০০০\tটাকা\n");
        let kept = "কাল  দেখা হবে\n\nআচ্ছা";
        assert_eq!(in_digits(kept), kept);
    }

    #[test]
    fn every_number_word_is_one_value() {
        for (units, times) in [(&BANGLA_UNITS, &BANGLA_TIMES[..]), (&HINDI_UNITS, &HINDI_TIMES[..])] {
            let mut seen = HashMap::new();
            let mut add = |word: &str, n: u64| assert_eq!(*seen.entry(same(word)).or_insert(n), n, "{word}");
            for (n, spellings) in (1..).zip(units) {
                for spelling in *spellings {
                    assert_eq!(number_word(spelling), Some(Word::Number(n)), "{spelling}");
                    add(spelling, n);
                }
            }
            for (word, times) in times {
                add(word, *times);
            }
        }
    }

    /// English words written in Bangla or Hindi letters are put back in English before this runs: a number word taken
    /// for one would never reach it.
    #[test]
    fn no_number_word_is_taken_for_english() {
        let all = BANGLA_UNITS.iter().chain(&HINDI_UNITS).flat_map(|s| s.iter());
        let times = BANGLA_TIMES.iter().chain(&HINDI_TIMES).map(|(w, _)| w);
        for word in all.chain(times) {
            assert_eq!(crate::spelled_english::in_english(word), *word);
        }
        for before in BANGLA_UNITS.iter().flat_map(|s| s.iter()).chain(&["দু", "ছ"]) {
            let hundreds = format!("{before}শো");
            assert_eq!(crate::spelled_english::in_english(&hundreds), hundreds);
        }
    }
}
