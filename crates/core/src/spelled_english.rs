// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! English words that the Hindi and Bangla models wrote in their own letters, back in English: "मीटिंग" and "মিটিং"
//! are "meeting". Neither model writes English letters, so a dictation that mixes in English ("kal ki meeting cancel ho
//! gayi") comes out all in Devanagari or Bangla.
//!
//! A word is found by its sound. Each common English word's pronunciation (from CMUdict, by
//! scripts/make-english-sounds.py) is spelled out the ways Hindi and Bangla spell English, and a word written that way is
//! that English word. Some letters only native words use: English t and d are always ट and ड (ট, ড), never त and द, and
//! English needs no ख, भ or ण; Hindi keeps long vowels and short apart. So मीटिंग is "meeting", while बात isn't "but"
//! nor दिन "din". A word the model clipped short ("रिपो" for "report") isn't found.

use crate::{
    common_words::zipf,
    lang::Language,
    roman::{Script, decomposed, script_of},
    work_words::work_word,
};
use std::{collections::HashMap, sync::OnceLock};

const PRONUNCIATIONS: &str = include_str!("../words/en-sounds.txt");
/// English words as Hindi usually writes them, which isn't how they sound in English: कॉलेज, मोबाइल, चैरिटी. Found by sound
/// they were missed, or came out as another word: पर्सेंट as "present". Picked by hand, Loudpaper's own.
const AS_HINDI_WRITES: &str = include_str!("../words/hi-english.txt");
/// The most spellings worked out for one pronunciation.
const MOST_SPELLINGS: usize = 32;
/// Bangla puts endings on the words it borrows: ফাইলটা "the file", অফিসে "at the office".
const BANGLA_ENDINGS: [(&str, &str); 10] = [
    ("গুলো", "গুলো"),
    ("গুলি", "গুলি"),
    ("টা", "টা"),
    ("টি", "টি"),
    ("কে", "কে"),
    ("তে", "তে"),
    ("ের", "এর"),
    ("ে", "এ"),
    ("র", "র"),
    ("এ", "এ"),
];
/// A native word much more common in its own language than the English word it's spelled like is in English is the
/// native word: में (7.5) isn't "man" (5.8), nor काम (6.1) "calm" (4.5). A loanword is about as common as the English
/// word (टीम 5.5, "team" 5.7; लैपटॉप 4.3, "laptop" 4.2).
const NATIVE_BY: f32 = 0.5;
/// Sounds in a short word, at most.
const SHORT: usize = 3;
/// A short word without English's letters (ट, ड, ॉ, ज़, फ; ট, ড, ফ, ্যা) is English only if the English word is at least
/// this common, and the word no more common than SHORT_NATIVE_ZIPF in its own language.
const SHORT_ENGLISH_ZIPF: f32 = 5.;
const SHORT_NATIVE_ZIPF: f32 = 4.;
/// How common, at least, the stem of a Bangla word with an ending must be on its own.
const STEM_ZIPF: f32 = 3.7;
/// Native words common enough, and spelled just as an English word would be, checked by hand.
const NATIVE: [&str; 206] = [
    "अंदर",
    "अगली",
    "अन्दर",
    "अर्थ",
    "इसी",
    "ईसा",
    "एक्स",
    "ओले",
    "करूँ",
    "करूं",
    "कर्ज",
    "कलम",
    "कान",
    "कुल",
    "क्रिया",
    "गिर",
    "गोल",
    "चीज",
    "चीज़",
    "जैन",
    "डंडी",
    "दें",
    "देन",
    "देर",
    "नूर",
    "परे",
    "पुल",
    "पोल",
    "प्रसन्न",
    "फलों",
    "फ़िर",
    "बडी",
    "बनें",
    "बलों",
    "बाई",
    "बाईस",
    "बिन",
    "बिल्ली",
    "बीस",
    "बेल",
    "बोल",
    "बोलो",
    "माई",
    "मार",
    "मारकर",
    "मील",
    "मेल",
    "मैं",
    "मोर",
    "यार",
    "रोज",
    "रोज़",
    "लूस",
    "लेन",
    "वार",
    "शेर",
    "शोर",
    "सकल",
    "सनी",
    "सफर",
    "सार",
    "सारी",
    "सुन",
    "सेवन",
    "सोर",
    "हरि",
    "हरी",
    "हवाई",
    "हिम",
    "होली",
    "অপর",
    "অলি",
    "আঁকা",
    "আনার",
    "আনারস",
    "আনে",
    "আসাম",
    "একটার",
    "এজন্য",
    "এরই",
    "ওনার",
    "কঙ্কাল",
    "কপাল",
    "করবি",
    "করাই",
    "করিম",
    "কর্মের",
    "কলম",
    "কলস",
    "কষ্ট",
    "কান",
    "কাম",
    "কার",
    "কারে",
    "কাল",
    "কিন",
    "কেন",
    "ক্রিয়া",
    "গঙ্গ",
    "গরু",
    "গলি",
    "গান",
    "গানে",
    "গোনা",
    "চিন",
    "জান",
    "জারজ",
    "জেলে",
    "টান",
    "ডান",
    "ডানা",
    "ডাল",
    "ডালের",
    "দান",
    "দাম",
    "দাস",
    "দেন",
    "দের",
    "দোষ",
    "নাক",
    "নিও",
    "পরই",
    "পরও",
    "পলি",
    "পাক",
    "পাপ",
    "পার",
    "পাল",
    "পাশ",
    "পেট",
    "প্রজনন",
    "প্রজননের",
    "প্রশ্ন",
    "ফির",
    "ফুটে",
    "ফুল",
    "ফের",
    "ফেল",
    "ফেলবে",
    "ফেলল",
    "ফেললাম",
    "ফেললে",
    "ফেললো",
    "ফেলে",
    "ফেলো",
    "বললো",
    "বলের",
    "বলো",
    "বাই",
    "বানান",
    "বাম",
    "বারো",
    "বিকাশ",
    "বিন",
    "বীর",
    "বেন",
    "ব্যর্থ",
    "ব্যাস",
    "ভান",
    "ভালই",
    "মটর",
    "মশা",
    "মশার",
    "মান",
    "মাপ",
    "মামা",
    "মার",
    "মাল",
    "মিল",
    "মীর",
    "যাক",
    "যান",
    "যাব",
    "রং",
    "রাজার",
    "রানি",
    "রানির",
    "রোববার",
    "লাফ",
    "লাভার",
    "লাল",
    "লাশ",
    "লোভ",
    "শনি",
    "শাক",
    "শুন",
    "শূন্য",
    "শোক",
    "শ্রী",
    "সঙ্গ",
    "সফর",
    "সাক্ষ্য",
    "সান",
    "সাব",
    "সার",
    "সাল",
    "সিং",
    "সুর",
    "সূর্য",
    "সেন",
    "হাট",
    "হান",
    "হার",
    "হাল",
    "হিম",
    "হুম",
];
/// Spelled like two English words, and the less common one: लेट is "late", not "let".
const RATHER: [(&str, &str); 15] = [
    ("लेट", "late"),
    ("रेड", "red"),
    ("রেড", "red"),
    ("ফোন", "phone"),
    ("লিস্ট", "list"),
    ("लिस्ट", "list"),
    ("आइस", "ice"),
    ("जूस", "juice"),
    ("फ़र्म", "firm"),
    ("फर्म", "firm"),
    ("कॉम", "com"),
    ("পেন", "pen"),
    ("ফেল", "fail"),
    ("फेल", "fail"),
    ("ফ্লো", "flow"),
];

/// English words that are names, spelled as English writes them: "फ्राइडे" is "Friday", "इंडिया" "India", "গুগল"
/// "Google". Not "may": मे is more often में spelled short than the month.
const NAMES: [&str; 45] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
    "January",
    "February",
    "March",
    "April",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
    "English",
    "India",
    "America",
    "England",
    "London",
    "Pakistan",
    "Bangladesh",
    "Dubai",
    "China",
    "Japan",
    "Canada",
    "Australia",
    "Europe",
    "Delhi",
    "Mumbai",
    "Dhaka",
    "Kolkata",
    "Google",
    "Microsoft",
    "Facebook",
    "Instagram",
    "WhatsApp",
    "YouTube",
    "LinkedIn",
    "Netflix",
    "iPhone",
    "Christmas",
];

/// `english` with its capitals, if it's a name.
fn as_written(english: &'static str) -> &'static str {
    as_name(english).unwrap_or(english)
}

/// The name `word` is, spelled as English writes it: "friday" is "Friday".
pub(crate) fn as_name(word: &str) -> Option<&'static str> {
    NAMES.iter().find(|name| name.eq_ignore_ascii_case(word)).copied()
}

/// How "do", after a word, starts: "ट्री करो" is "try it", as nobody does a tree.
const DO: [&str; 4] = ["कर", "किय", "कीज", "কর"];

/// `text` with each Devanagari or Bangla word that is an English word in English letters, and a Bangla ending it had
/// after it as a word of its own ("ফাইলটা" is "file টা").
pub fn in_english(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let word_len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let (word, after) = rest.split_at(word_len);
        match english(word) {
            Some((english, ending)) => {
                let next = after.trim_start();
                let tried = english == "tree" && ending.is_none() && DO.iter().any(|word| next.starts_with(word));
                out.push_str(if tried { "try" } else { as_written(english) });
                if let Some(ending) = ending {
                    out.push(' ');
                    out.push_str(ending);
                }
            }
            None => out.push_str(word),
        }
        let space_len = after.find(|c: char| !c.is_whitespace()).unwrap_or(after.len());
        out.push_str(&after[..space_len]);
        rest = &after[space_len..];
    }
    out
}

/// How many words of `text` are English written in Devanagari or Bangla.
pub fn english_words(text: &str) -> usize {
    text.split_whitespace().filter(|w| english(w).is_some()).count()
}

/// The English word `word` is, and the Bangla ending it had.
fn english(word: &str) -> Option<(&'static str, Option<&'static str>)> {
    let script = word.chars().next().and_then(script_of)?;
    if !word.chars().all(|c| script_of(c) == Some(script)) || is_native(word) {
        return None;
    }
    if let Some(english) = english_whole(word, script) {
        return Some((english, None));
    }
    if let Some(english) = work_word(word) {
        return Some((english, None));
    }
    if script == Script::Bangla {
        for (ending, alone) in BANGLA_ENDINGS {
            // a borrowed word is said on its own too (অফিস, ফাইল); a native verb's stem isn't (শুনে, ফিরতে)
            if let Some(stem) = word.strip_suffix(ending)
                && zipf(stem, Language::Bangla) >= STEM_ZIPF
                && !is_native(stem)
                && zipf(word, Language::Bangla) <= zipf(stem, Language::Bangla) + NATIVE_BY
                && let Some(english) = english_whole(stem, script)
            {
                return Some((english, Some(alone)));
            }
        }
    }
    None
}

fn english_whole(word: &str, script: Script) -> Option<&'static str> {
    let as_listed = decomposed(word);
    if let Some((_, english)) = RATHER.iter().find(|(w, _)| decomposed(w) == as_listed) {
        return Some(english);
    }
    if script == Script::Devanagari
        && let Some(english) = as_hindi_writes().get(as_listed.as_str())
    {
        return Some(english);
    }
    let language = if script == Script::Bangla { Language::Bangla } else { Language::Hindi };
    let sound = sound(word, script);
    let (english, english_zipf) = spellings(script).get(sound.as_str())?;
    let native_zipf = zipf(word, language);
    if native_zipf > english_zipf + NATIVE_BY {
        return None;
    }
    // A short word with no letter only English words use is too often a native one (कान, हिम, কলম, মাপ): only a
    // common English word, and a word rare in the language, will do.
    let short = sound.chars().count() <= SHORT;
    let marked = sound.contains(['T', 'D', 'O', 'z', 'f']) || (script == Script::Bangla && sound.contains('E'));
    if short && !marked && (*english_zipf < SHORT_ENGLISH_ZIPF || native_zipf > SHORT_NATIVE_ZIPF) {
        return None;
    }
    Some(english)
}

fn as_hindi_writes() -> &'static HashMap<String, &'static str> {
    static WORDS: OnceLock<HashMap<String, &str>> = OnceLock::new();
    let pairs = || AS_HINDI_WRITES.lines().filter_map(|line| line.split_once('\t'));
    WORDS.get_or_init(|| pairs().map(|(hindi, english)| (decomposed(hindi), english)).collect())
}

/// The native lists hold words as typed; a model may write ज़ as one letter or two.
fn is_native(word: &str) -> bool {
    static AS_LISTED: OnceLock<Vec<String>> = OnceLock::new();
    let listed = AS_LISTED.get_or_init(|| NATIVE.iter().map(|w| decomposed(w)).collect());
    listed.contains(&decomposed(word))
}

/// Every common English word by the ways `script` spells it, the commonest word for a spelling two share.
fn spellings(script: Script) -> &'static HashMap<String, (&'static str, f32)> {
    static HINDI: OnceLock<HashMap<String, (&str, f32)>> = OnceLock::new();
    static BANGLA: OnceLock<HashMap<String, (&str, f32)>> = OnceLock::new();
    let cell = if script == Script::Bangla { &BANGLA } else { &HINDI };
    cell.get_or_init(|| {
        let mut all: HashMap<String, (&str, f32)> = HashMap::new();
        for line in PRONUNCIATIONS.lines() {
            let mut parts = line.split('\t');
            let (Some(word), Some(Ok(zipf)), Some(phones)) =
                (parts.next(), parts.next().map(str::parse::<f32>), parts.next())
            else {
                continue;
            };
            let phones: Vec<&str> = phones.split(' ').collect();
            for spelling in spell(&phones, script) {
                // two letters are too few to tell an English word from a native one
                if spelling.chars().count() < 3 {
                    continue;
                }
                let best = all.entry(spelling).or_insert((word, zipf));
                if zipf > best.1 {
                    *best = (word, zipf);
                }
            }
        }
        all
    })
}

/// The ways `script` spells a pronunciation, as sounds (see [`sound`]).
fn spell(phones: &[&str], script: Script) -> Vec<String> {
    let bangla = script == Script::Bangla;
    let syllables = phones.iter().filter(|p| is_vowel(p)).count();
    let mut spellings = vec![String::new()];
    for (i, phone) in phones.iter().enumerate() {
        let base = phone.trim_end_matches(|c: char| c.is_ascii_digit());
        let stress = phone.strip_prefix(base).unwrap_or("");
        let first = i == 0;
        let last = i + 1 == phones.len();
        let next = phones.get(i + 1).map_or("", |p| p.trim_end_matches(|c: char| c.is_ascii_digit()));
        let after_consonant = i > 0 && !is_vowel(phones[i - 1]);
        let ways: &[&str] = match (base, bangla) {
            ("AH", _) if first => &["a"],
            ("AH", false) if last && stress == "0" => &["", "A"],
            ("AH", false) => &[""],
            // a weak "uh" Bangla writes as ি, in a longer word only (মিনিট্স, "minutes"; দিন isn't "than")
            ("AH", true) if stress == "0" && syllables > 1 => &["", "A", "e", "i"],
            ("AH", true) if stress == "0" => &["", "A", "e"],
            ("AH", true) => &["", "A", "o"],
            // the o of "doctor" is ऑ, the a of "car" आ: before r only
            ("AA", false) if next == "R" => &["A"],
            ("AA", false) => &["O"],
            ("AA", true) if first => &["a", "A"],
            ("AA", true) => &["A", "", "o"],
            ("AO", false) if next == "R" => &["o", "O", "A"],
            ("AO", false) => &["O", "o"],
            ("AO", true) if first => &["a", "A", "o"],
            ("AO", true) => &["A", "o", ""],
            ("OW", _) => &["o"],
            // Indian English says the a of pass, class, ask and chance long, as British English does
            ("AE", false) if matches!(next, "S" | "F" | "TH" | "N") => &["E", "e", "A"],
            ("AE", false) => &["E", "e"],
            ("AE", true) if first => &["aE", "e", "A"],
            ("AE", true) => &["E", "A", "e"],
            ("EH" | "EY", _) => &["e"],
            ("IH", _) => &["i"],
            // before another vowel it's written short too: आइडिया, मीडिया
            ("IY", false) if phones.get(i + 1).is_some_and(|p| is_vowel(p)) => &["I", "i"],
            ("IY", false) => &["I"],
            ("IY", true) => &["i"],
            ("UH", false) => &["u"],
            ("UW", false) => &["U", "u"],
            ("UH" | "UW", true) => &["u"],
            ("AY", false) => &["Ai", "AI"],
            ("AY", true) => &["Ai"],
            ("AW", _) => &["Au"],
            ("OY", _) => &["Oy", "oy", "Ai"],
            ("ER", false) if first => &["ar"],
            ("ER", false) => &["r"],
            ("ER", true) => &["r", "Ar"],
            ("K", _) => &["k"],
            ("G", _) => &["g"],
            ("CH", _) => &["c"],
            ("JH", _) => &["j"],
            ("T", _) => &["T"],
            ("TH", _) => &["Q"],
            ("D", _) => &["D"],
            ("DH", _) => &["W"],
            ("N", _) => &["n"],
            ("NG", _) if next == "K" || next == "G" => &["n"],
            ("NG", _) => &["ng"],
            ("M", false) if next == "P" || next == "B" => &["n", "m"],
            ("M", true) if next == "P" || next == "B" => &["m", "ng", "n"],
            ("M", _) => &["m"],
            ("P", _) => &["p"],
            ("B", _) => &["b"],
            ("V", _) => &["v"],
            ("W", false) => &["v"],
            ("W", true) if first => &["oy", "o"],
            ("W", true) if after_consonant => &["uy", "oy"],
            ("W", true) => &["y"],
            ("F", _) => &["f"],
            ("Y", true) if first => &["iy", "y"],
            ("Y", _) => &["y"],
            ("R", _) => &["r"],
            ("L", _) => &["l"],
            ("S", _) => &["s"],
            ("SH", _) => &["S"],
            ("Z", false) => &["z", "j", "s"],
            ("Z", true) => &["j", "s"],
            ("ZH", true) => &["j", "S"],
            ("ZH", false) => &["j", "S", "z"],
            ("HH", _) => &["h"],
            _ => return Vec::new(),
        };
        let mut longer = Vec::with_capacity(spellings.len() * ways.len());
        'out: for spelling in &spellings {
            for way in ways {
                if longer.len() == MOST_SPELLINGS {
                    break 'out;
                }
                longer.push(format!("{spelling}{way}"));
            }
        }
        spellings = longer;
    }
    spellings.into_iter().map(tidy).collect()
}

fn is_vowel(phone: &str) -> bool {
    phone.ends_with(|c: char| c.is_ascii_digit())
}

/// How a word sounds, letter by letter, in the letters [`spell`] uses: one for each sound English has, X for one it
/// doesn't, so a word with one is never English.
fn sound(word: &str, script: Script) -> String {
    let chars: Vec<char> = decomposed(word).chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // in Bangla, য under a letter with া is the a of "bank" (ব্যাংক); English has no other (বাক্য, রাজ্য)
        if script == Script::Bangla && c == '্' && chars.get(i + 1) == Some(&'য') && chars.get(i + 2) != Some(&'়')
        {
            if chars.get(i + 2) == Some(&'া') {
                out.push('E');
                i += 3;
            } else {
                out.push('X');
                i += 2;
            }
            continue;
        }
        if c == '\u{093C}' || c == '\u{09BC}' {
            // the dot under: ज़ is z, ড় and ड़ are a sound English hasn't, য় is y
            match out.pop() {
                Some('j') if script == Script::Devanagari => out.push('z'),
                Some('X') if i > 0 && chars[i - 1] == 'য' => out.push('y'),
                Some('D') => out.push('X'),
                Some(other) => out.push(other),
                None => {}
            }
            i += 1;
            continue;
        }
        out.push_str(letter(c, script));
        i += 1;
    }
    tidy(out)
}

/// One letter's sound. Ones English is never spelled with are X: ष and ষ, ऋ and ৃ, the nasal dot ँ and ঁ, Bangla's
/// long ী and ূ (borrowed words take the short ones) and its য for j; and digits, other scripts.
fn letter(c: char, script: Script) -> &'static str {
    match script {
        Script::Devanagari => match c {
            'क' => "k",
            'ग' => "g",
            'ङ' | 'ञ' | 'न' | 'ं' => "n",
            'च' => "c",
            'ज' => "j",
            'ट' => "T",
            'ड' => "D",
            'थ' => "Q",
            'द' => "W",
            'प' => "p",
            'फ' => "f",
            'ब' => "b",
            'म' => "m",
            'य' => "y",
            'र' => "r",
            'ल' => "l",
            'व' => "v",
            'श' => "S",
            'स' => "s",
            'ह' => "h",
            'अ' => "a",
            'आ' | 'ा' => "A",
            'इ' | 'ि' => "i",
            'ई' | 'ी' => "I",
            'उ' | 'ु' => "u",
            'ऊ' | 'ू' => "U",
            'ए' | 'े' => "e",
            'ऐ' | 'ै' | 'ऍ' | 'ॅ' => "E",
            'ओ' | 'ो' => "o",
            'ऑ' | 'ॉ' => "O",
            '्' | 'ः' => "",
            _ => "X",
        },
        Script::Bangla => match c {
            'ক' => "k",
            'গ' => "g",
            'ঙ' | 'ঞ' | 'ন' => "n",
            'ং' => "ng",
            'চ' => "c",
            'জ' => "j",
            'ট' => "T",
            'ড' => "D",
            'থ' => "Q",
            'দ' => "W",
            'প' => "p",
            'ফ' => "f",
            'ব' => "b",
            'ভ' => "v",
            'ম' => "m",
            'র' => "r",
            'ল' => "l",
            'শ' => "S",
            'স' => "s",
            'হ' => "h",
            'অ' => "a",
            'আ' | 'া' => "A",
            'ই' | 'ি' => "i",
            'উ' | 'ু' => "u",
            'এ' | 'ে' => "e",
            'ও' | 'ো' => "o",
            '্' | 'ঃ' => "",
            _ => "X",
        },
    }
}

/// One of a doubled sound (क्क), and the y of -ia left out (आइडिया, "idea").
fn tidy(sound: String) -> String {
    let mut out = String::with_capacity(sound.len());
    for c in sound.chars() {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out.replace("iyA", "iA").replace("IyA", "IA")
}

/// A Hindi dictation, read by the Hindi model, as worth reading again with the Hinglish one: enough of its words are
/// English in Devanagari, or not Hindi words at all (English the Hindi model clipped, "क्लाइट", "एनोइंग"). A word or
/// two of either is common in plain Hindi (कंपनी, a name), so it takes two English, or three of both, and one word in
/// eight.
pub fn worth_reading_hinglish(text: &str) -> bool {
    let words =
        text.split_whitespace().map(bare).filter(|w| w.chars().any(|c| script_of(c) == Some(Script::Devanagari)));
    let (mut all, mut found, mut strange) = (0, 0, 0);
    for word in words {
        all += 1;
        if english(word).is_some() {
            found += 1;
        } else if zipf(word, Language::Hindi) == 0. && word.chars().count() > 1 {
            strange += 1;
        }
    }
    (found >= 2 || (found >= 1 && found + strange >= 3)) && (found + strange) * 8 >= all
}

/// A Hindi dictation as the Hindi model read it, with the English the Hinglish model heard put in.
///
/// The Hindi model is the better at Hindi and writes English as it sounds ("आईल फिनिश द रिपो"); the Hinglish model
/// writes English in English ("I have finished the report") but gets Hindi wrong more often ("अगले महीने" as
/// "अखिलियमाने"). The two are lined up word by word by sound, an English word against the Devanagari that sounds like
/// it, and each English word goes in place of what the Hindi model wrote there; everything else is the Hindi model's.
pub fn with_english_from(hindi: &str, hinglish: &str) -> String {
    let h: Vec<&str> = hindi.split_whitespace().collect();
    let q: Vec<&str> = hinglish.split_whitespace().collect();
    let steps = line_up(&h, &q);
    // which steps put in an English word of the Hinglish model's
    let mut put_in: Vec<bool> = steps
        .iter()
        .map(|step| match *step {
            Step::Both(i, j, cost) => {
                is_latin(q[j]) && is_devanagari(h[i]) && (cost <= LIKE || (known(q[j]) && !plainly_hindi(h[i])))
            }
            _ => false,
        })
        .collect();
    // whether English was put in on either side, past words only one reading has
    let near_english = |put_in: &[bool], at: usize| {
        let skip = |k: &usize| match steps[*k] {
            Step::OnlyHinglish(j) => !is_latin(q[j]) || is_short(q[j]),
            Step::OnlyHindi(_) => true,
            Step::Both(..) => false,
        };
        let before = (0..at).rev().find(|k| !skip(k));
        let after = (at + 1..steps.len()).find(|k| !skip(k));
        let english =
            |k: usize| put_in[k] || matches!(steps[k], Step::OnlyHinglish(j) if is_latin(q[j]) && !is_short(q[j]));
        (before.is_some_and(english), after.is_some_and(english))
    };
    // a common Hindi word against English, with English put in on both sides, is likelier English misheard (इन in
    // "send me the इन invoices")
    let inside: Vec<usize> = (0..steps.len())
        .filter(|at| matches!(steps[*at], Step::Both(i, j, _) if !put_in[*at] && known(q[j]) && is_devanagari(h[i])))
        .filter(|at| near_english(&put_in, *at) == (true, true))
        .collect();
    for at in inside {
        put_in[at] = true;
    }
    let mut out: Vec<&str> = Vec::with_capacity(h.len());
    for (at, step) in steps.iter().enumerate() {
        match *step {
            Step::Both(i, j, _) => out.push(if put_in[at] { q[j] } else { h[i] }),
            // English the Hindi model wrote nothing for, beside English put in: a word it ran into the next
            Step::OnlyHinglish(j) => {
                // a word of one or two letters only inside English: "जल्दी से ये addicted" isn't "से he addicted"
                let (before, after) = near_english(&put_in, at);
                if known(q[j]) && (before && after || (!is_short(q[j]) && (before || after))) {
                    out.push(q[j]);
                }
            }
            // a word of the Hindi model's the Hinglish one had nothing for, inside English put in: part of an English
            // word it split ("टू नाइट" for "tonight")
            Step::OnlyHindi(i) => {
                let (before, after) = near_english(&put_in, at);
                if !(before && after) && !((before || after) && !plainly_hindi(h[i]) && english(bare(h[i])).is_none()) {
                    out.push(h[i]);
                }
            }
        }
    }
    out.join(" ")
}

/// The same with the English model's reading in place of the Hinglish one's: that model is in memory already, but
/// writes the Hindi it hears in English letters too ("asarki hai", "key" for की), so it's trusted less. An English
/// word goes in only for a Devanagari word that sounds like it and isn't common Hindi, and Hindi words are dropped
/// only between English put in, and only when not common.
pub fn with_english_from_english_model(hindi: &str, english: &str) -> String {
    let h: Vec<&str> = hindi.split_whitespace().collect();
    let q: Vec<&str> = english.split_whitespace().collect();
    let steps = line_up(&h, &q);
    let english_at = |k: usize| match steps[k] {
        Step::Both(_, j, _) | Step::OnlyHinglish(j) => surely_english(q[j]),
        Step::OnlyHindi(_) => false,
    };
    let mut out: Vec<&str> = Vec::with_capacity(h.len());
    let mut at = 0;
    while at < steps.len() {
        // a stretch the English model wrote in English, allowing a word it wrote for nothing the Hindi model heard
        let mut end = at;
        while end < steps.len() && (english_at(end) || matches!(steps[end], Step::OnlyHindi(_)) && end > at) {
            end += 1;
        }
        while end > at && !english_at(end - 1) {
            end -= 1;
        }
        let hindi_words: Vec<&str> = steps[at..end]
            .iter()
            .filter_map(|step| match *step {
                Step::Both(i, ..) | Step::OnlyHindi(i) => Some(h[i]),
                Step::OnlyHinglish(_) => None,
            })
            .collect();
        let english_words = steps[at..end].iter().filter(|step| !matches!(step, Step::OnlyHindi(_))).count();
        let common = hindi_words.iter().filter(|w| common_hindi(w)).count();
        // two English words or more, over Hindi that's mostly not common Hindi: the English model's
        if english_words >= ENGLISH_STRETCH && common * 3 <= hindi_words.len() {
            out.extend(steps[at..end].iter().filter_map(|step| match *step {
                Step::Both(_, j, _) | Step::OnlyHinglish(j) => Some(q[j]),
                Step::OnlyHindi(_) => None,
            }));
            at = end;
            continue;
        }
        if let Step::Both(i, ..) | Step::OnlyHindi(i) = steps[at] {
            out.push(h[i]);
        }
        at += 1;
    }
    out.join(" ")
}

/// How many English words in a row, at least, the English model's reading must have to replace the Hindi model's.
const ENGLISH_STRETCH: usize = 2;

/// How unlike, at most, an English word and the Devanagari it's lined up with may sound for the English to replace
/// a common Hindi word: 0 the same, 1 nothing alike.
const LIKE: f32 = 0.5;
/// What leaving a word unmatched costs, against matching it with one unlike it: two of these are a full mismatch.
const UNMATCHED: f32 = 0.45;

#[derive(Clone, Copy, Debug)]
enum Step {
    /// A word of each, and how unlike they sound.
    Both(usize, usize, f32),
    OnlyHindi(usize),
    OnlyHinglish(usize),
}

/// The two readings lined up, word by word, at the least cost.
fn line_up(h: &[&str], q: &[&str]) -> Vec<Step> {
    let sounds_h: Vec<Vec<String>> = h.iter().map(|w| sounds_of(w)).collect();
    let sounds_q: Vec<Vec<String>> = q.iter().map(|w| sounds_of(w)).collect();
    let unlike = |i: usize, j: usize| -> f32 {
        let (a, b) = (bare(h[i]), bare(q[j]));
        if a.to_lowercase() == b.to_lowercase() || english(a).is_some_and(|(e, _)| e.eq_ignore_ascii_case(b)) {
            return 0.;
        }
        let mut best: f32 = if is_latin(a) != is_latin(b) && sounds_q[j].is_empty() { 0.6 } else { 1. };
        for x in &sounds_h[i] {
            for y in &sounds_q[j] {
                best = best.min(distance(x, y));
            }
        }
        best
    };
    let (n, m) = (h.len(), q.len());
    let mut cost = vec![vec![0f32; m + 1]; n + 1];
    for i in 0..=n {
        for j in 0..=m {
            cost[i][j] = match (i, j) {
                (0, 0) => 0.,
                (0, _) => cost[0][j - 1] + UNMATCHED,
                (_, 0) => cost[i - 1][0] + UNMATCHED,
                _ => (cost[i - 1][j - 1] + unlike(i - 1, j - 1))
                    .min(cost[i - 1][j] + UNMATCHED)
                    .min(cost[i][j - 1] + UNMATCHED),
            };
        }
    }
    let (mut i, mut j, mut steps) = (n, m, Vec::new());
    while i > 0 || j > 0 {
        if i > 0 && j > 0 {
            let both = unlike(i - 1, j - 1);
            if (cost[i][j] - (cost[i - 1][j - 1] + both)).abs() < 1e-4 {
                steps.push(Step::Both(i - 1, j - 1, both));
                (i, j) = (i - 1, j - 1);
                continue;
            }
        }
        if i > 0 && (j == 0 || (cost[i][j] - (cost[i - 1][j] + UNMATCHED)).abs() < 1e-4) {
            steps.push(Step::OnlyHindi(i - 1));
            i -= 1;
        } else {
            steps.push(Step::OnlyHinglish(j - 1));
            j -= 1;
        }
    }
    steps.reverse();
    steps
}

/// The ways a word sounds: a Devanagari word's one, or the ways Hindi spells an English word (none for one not among
/// the common ones).
fn sounds_of(word: &str) -> Vec<String> {
    let word = bare(word);
    if !word.is_empty() && word.chars().all(|c| script_of(c) == Some(Script::Devanagari)) {
        return vec![sound(word, Script::Devanagari)];
    }
    let lower = word.to_lowercase();
    pronunciations().get(lower.as_str()).map_or(Vec::new(), |all| {
        all.iter().flat_map(|phones| spell(&phones.split(' ').collect::<Vec<_>>(), Script::Devanagari)).collect()
    })
}

/// Each common English word's pronunciations.
fn pronunciations() -> &'static HashMap<&'static str, Vec<&'static str>> {
    static BY_WORD: OnceLock<HashMap<&str, Vec<&str>>> = OnceLock::new();
    BY_WORD.get_or_init(|| {
        let mut all: HashMap<&str, Vec<&str>> = HashMap::new();
        for line in PRONUNCIATIONS.lines() {
            let mut parts = line.split('\t');
            if let (Some(word), Some(_), Some(phones)) = (parts.next(), parts.next(), parts.next()) {
                all.entry(word).or_default().push(phones);
            }
        }
        for (word, phones) in SHORT_WORDS {
            all.entry(word).or_default().push(phones);
        }
        all
    })
}

/// English words of one or two letters, which the word list leaves out (too short to tell in Hindi's letters) but a
/// Hinglish reading lines up by: "I should be there" against "आई शुड बी देयर".
const SHORT_WORDS: [(&str, &str); 24] = [
    ("i", "AY1"),
    ("a", "AH0"),
    ("to", "T UW1"),
    ("in", "IH0 N"),
    ("is", "IH1 Z"),
    ("it", "IH1 T"),
    ("of", "AH1 V"),
    ("on", "AA1 N"),
    ("we", "W IY1"),
    ("be", "B IY1"),
    ("me", "M IY1"),
    ("he", "HH IY1"),
    ("my", "M AY1"),
    ("so", "S OW1"),
    ("do", "D UW1"),
    ("go", "G OW1"),
    ("no", "N OW1"),
    ("at", "AE1 T"),
    ("an", "AE1 N"),
    ("or", "AO1 R"),
    ("if", "IH1 F"),
    ("up", "AH1 P"),
    ("by", "B AY1"),
    ("us", "AH1 S"),
];

/// How unlike two sounds are: the letters to change, over the longer's length.
fn distance(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let here = row[j + 1];
            row[j + 1] = (row[j + 1] + 1).min(row[j] + 1).min(before + usize::from(x != y));
            before = here;
        }
    }
    row[b.len()] as f32 / a.len().max(b.len()).max(1) as f32
}

/// A word of one or two letters ("he", "I"): too short to say much about what's beside it.
fn is_short(word: &str) -> bool {
    bare(word).chars().count() <= 2
}

/// An English word in English letters among the common ones. The Hinglish model sometimes writes Hindi in English
/// letters ("Bimhari Kendriya" for बीमारी केंद्रीय), or half a word ("transpor").
fn known(word: &str) -> bool {
    let word = bare(word);
    is_latin(word) && (zipf(word, Language::English) > 0. || word.chars().all(|c| c.is_ascii_uppercase()))
}

/// An English word the English model wouldn't write for Hindi it heard: common in English, or an acronym.
fn surely_english(word: &str) -> bool {
    let word = bare(word);
    is_latin(word) && (zipf(word, Language::English) >= SURELY_ENGLISH || word.chars().all(|c| c.is_ascii_uppercase()))
}

/// A Hindi word too common to be English the Hindi model wrote in its letters, unless its dictionary says it is.
fn common_hindi(word: &str) -> bool {
    let word = bare(word);
    zipf(word, Language::Hindi) >= COMMON_HINDI && english(word).is_none()
}

const SURELY_ENGLISH: f32 = 3.0;
const COMMON_HINDI: f32 = 5.0;

fn is_devanagari(word: &str) -> bool {
    word.chars().any(|c| script_of(c) == Some(Script::Devanagari))
}

fn is_latin(word: &str) -> bool {
    word.chars().any(|c| c.is_ascii_alphabetic())
}

/// Every letter Devanagari and the word common in Hindi (a misheard English word rarely is), and not English.
fn plainly_hindi(word: &str) -> bool {
    let word = bare(word);
    !is_latin(word) && zipf(word, Language::Hindi) >= 5. && english(word).is_none()
}

/// A word without the punctuation around it.
fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| c.is_ascii_punctuation() || c == '।' || c == '॥')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_hindi_borrowed_are_english_again_however_it_writes_them() {
        for (hindi, english) in [
            ("चैरिटीज", "charities"),
            ("चरटी", "charity"),
            ("कलर", "color"),
            ("रजिस्ट्रेशन", "registration"),
            ("कॉलम", "column"),
            ("पर्सेंट", "percent"),
            ("सॉफ़्टवेयर", "software"),
            ("चार्ट", "chart"),
        ] {
            assert_eq!(in_english(hindi), english);
        }
        // every line has both, and none is a word Hindi has of its own
        for line in AS_HINDI_WRITES.lines() {
            let (hindi, english) = line.split_once('\t').unwrap();
            assert!(!is_native(hindi) && !NATIVE.contains(&hindi), "{hindi}");
            assert_eq!(in_english(hindi), english);
        }
    }

    #[test]
    fn what_is_done_is_a_try_not_a_tree() {
        assert_eq!(in_english("अब ट्री करो"), "अब try करो");
        assert_eq!(in_english("ट्री किया था"), "try किया था");
        assert_eq!(in_english("एक ট্রি করা"), "एक try করা");
        assert_eq!(in_english("ये ट्री बड़ा है"), "ये tree बड़ा है");
        assert_eq!(in_english("साइट डेप्ली करो"), "site deploy करो");
    }

    #[test]
    fn english_words_come_back() {
        assert_eq!(in_english("कल की मीटिंग कैंसल हो गई"), "कल की meeting cancel हो गई");
        assert_eq!(in_english("मेरा लैपटॉप चार्ज पर लगा है"), "मेरा laptop charge पर लगा है");
        assert_eq!(in_english("আমার অফিসে অনেক কাজ ছিল"), "আমার office এ অনেক কাজ ছিল");
        assert_eq!(in_english("ফাইলটা পাঠাও"), "file টা পাঠাও");
        assert_eq!(in_english("শুনে ফিরতে কালকে"), "শুনে ফিরতে কালকে");
        assert_eq!(english_words("कल की मीटिंग कैंसल हो गई"), 2);
    }

    #[test]
    fn names_come_back_with_their_capitals() {
        assert_eq!(in_english("फ्राइडे को इंडिया जाना है"), "Friday को India जाना है");
        assert_eq!(in_english("मंडे की मीटिंग गूगल मीट पर"), "Monday की meeting Google meet पर");
        assert_eq!(in_english("ফ্রাইডে মানডে গুগল ইন্ডিয়া"), "Friday Monday Google India");
        assert_eq!(in_english("मार्च में"), "March में");
        // not names: as they were
        assert_eq!(in_english("ये ट्री बड़ा है"), "ये tree बड़ा है");
        for name in NAMES {
            assert_eq!(as_written(Box::leak(name.to_lowercase().into_boxed_str())), name);
        }
        assert_eq!(as_written("meeting"), "meeting");
    }

    #[test]
    fn the_hinglish_models_english_goes_in_where_the_hindi_one_misheard() {
        let hindi = "आईल फिनिश द रिपो टू नाइट लेकिन कल सुबह थोड़ा लेट आऊंगा";
        let hinglish = "I have finished the report tonight, लेकिन काल सुबह थोड़ा लेट आऊंगा.";
        assert_eq!(with_english_from(hindi, hinglish), "I have finished the report tonight, लेकिन कल सुबह थोड़ा लेट आऊंगा");
        // Hindi the Hindi model had right stays, however the Hinglish one heard it
        let hindi = "कुछ मिनट्स मैं वापस आती हूं";
        let merged = with_english_from(hindi, "कुछ minutes में वो पसंदीदा हूं");
        assert_eq!(in_english(&merged), "कुछ minutes मैं वापस आती हूं");
        // English of one or two letters lines up too, but goes in alone only inside English
        let hindi = "मैं अभी घर से निकल रहा हूँ आई शुड बी देयर इन ट्वेंटी मिनट्स";
        let hinglish = "मैं अभी घर से निकल रहा हूं। I should be there in twenty minutes.";
        assert_eq!(with_english_from(hindi, hinglish), "मैं अभी घर से निकल रहा हूँ I should be there in twenty minutes.");
        let hindi = "आई मीन कितना जल्दी से ये डिक्टेट कर पा रहा है";
        let hinglish = "I mean कितना जल्दी से he addicted कर पा रहा है";
        assert_eq!(with_english_from(hindi, hinglish), "I mean कितना जल्दी से ये addicted कर पा रहा है");
        assert!(worth_reading_hinglish("कल का मीटिंग कैंसल हो गया है नया टाइम मैं आपको बाद में बताऊगा"));
        assert!(!worth_reading_hinglish("कल हम घर जाएंगे और कंपनी में मिलेंगे"));
    }

    #[test]
    fn hindi_and_bangla_words_that_sound_english_stay() {
        for text in ["कल काम पर दिन बात थोड़ा पास", "কাল কাজ দিন কথা পাশ মন কেন", "हम आपको बाद में बताएंगे"]
        {
            assert_eq!(in_english(text), text);
        }
    }
}

#[cfg(test)]
mod collisions {
    use super::*;

    /// Lists the common Hindi and Bangla words whose sound is an English word's, to sort out by hand.
    #[test]
    #[ignore]
    fn list_collisions() {
        for (file, script) in [("words/hi.txt", Script::Devanagari), ("words/bn.txt", Script::Bangla)] {
            let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/").to_string() + file).unwrap();
            for line in text.lines() {
                let (word, z) = line.split_once('\t').unwrap();
                if !word.chars().all(|c| script_of(c) == Some(script)) {
                    continue;
                }
                if let Some((english, ez)) = spellings(script).get(sound(word, script).as_str())
                    && english_whole(word, script).is_some()
                {
                    println!("{file}\t{word}\t{z}\t{english}\t{ez}");
                }
            }
        }
    }

    #[test]
    fn english_model_puts_in_its_stretches_of_english_and_leaves_hindi() {
        // read from the recordings of these lines
        let cases = [
            (
                "प्लीस सैंड वथ थ इन वोसे बा फ्राइदे वर्ना पायमेंट अगले महीने होगा",
                "Please send me the invoices by Friday.",
                "Please send me the invoices by Friday. वर्ना पायमेंट अगले महीने होगा",
            ),
            (
                "मैं अभी घर से निकल रहा हूँ ई शुल् बे थेर इन त्वेंटी मैट",
                "I should be there in twenty minutes.",
                "मैं अभी घर से निकल रहा हूँ I should be there in twenty minutes.",
            ),
            // nothing heard in English: the Hindi stays as it was
            ("कल का मीटिंग कैंसल हो गया है", "", "कल का मीटिंग कैंसल हो गया है"),
        ];
        for (hindi, english, merged) in cases {
            assert_eq!(with_english_from_english_model(hindi, english), merged, "{hindi}");
        }
    }
}
