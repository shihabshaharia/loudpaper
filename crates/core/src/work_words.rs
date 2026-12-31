// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! English words from work that the Hindi model spells its own way each time: one call had "deploy" as depli, deplo,
//! diploi and depl, "currency" as karensi and kaarensi. [`spelled_english`](crate::spelled_english) finds a word spelled
//! as it sounds; these are near it, so they're found by their consonants alone, from a short list, and only where Hindi
//! has no such word.

use crate::{
    common_words::zipf,
    lang::Language,
    roman::{Script, romanize, script_of},
};

/// Each word with its consonants as [`bones`] has them, and those it was also heard with.
const WORDS: [(&str, &[&str]); 62] = [
    ("amount", &["amnt"]),
    ("animation", &["anmsn"]),
    ("approve", &["aprv"]),
    ("artifact", &["artfkt", "artfktt", "artfkkt"]),
    ("backend", &["bknd"]),
    ("branch", &["brnc"]),
    ("browser", &["brjr", "brsr"]),
    ("budget", &["bjt"]),
    ("button", &["btn"]),
    ("campaign", &["kmpn"]),
    ("cancel", &["knsl"]),
    ("client", &["klnt"]),
    ("comment", &["kmnt"]),
    ("component", &["kmpnnt"]),
    ("content", &["kntnt"]),
    ("conversion", &["knvrsn", "knvrjn"]),
    ("currency", &["krns"]),
    ("custom", &["kstm"]),
    ("customer", &["kstmr"]),
    ("dashboard", &["dsbrd"]),
    ("database", &["dtbs"]),
    ("deadline", &["ddln"]),
    ("deploy", &["dpl"]),
    ("deployed", &["dpld"]),
    ("deployment", &["dplmnt"]),
    ("design", &["djn"]),
    ("designer", &["djnr"]),
    ("developer", &["dvlpr"]),
    ("development", &["dvlpmnt"]),
    ("document", &["dkmnt"]),
    ("domain", &["dmn"]),
    ("donate", &["dnt"]),
    ("donation", &["dnsn"]),
    ("download", &["dnld", "dnlod"]),
    ("feature", &["fcr"]),
    ("feedback", &["fdbk"]),
    ("frequency", &["frkvns", "frkns"]),
    ("frontend", &["frntnd"]),
    ("impact", &["impkt"]),
    ("incognito", &["inkgnt", "inkgn", "inknt", "inkngt"]),
    ("invoice", &["invs"]),
    ("loading", &["ldng"]),
    ("monthly", &["mntl"]),
    ("notification", &["ntfksn"]),
    ("payment", &["pmnt"]),
    ("production", &["prdksn"]),
    ("project", &["prjkt"]),
    ("prototype", &["prttp"]),
    ("railway", &["rlv"]),
    ("receipt", &["rspt"]),
    ("refresh", &["rfrs", "dfrs", "rfr"]),
    ("registration", &["rjstrsn"]),
    ("release", &["rls"]),
    ("schedule", &["sdl", "skdl"]),
    ("screenshot", &["skrnst"]),
    ("server", &["srvr"]),
    ("subscription", &["sbskrpsn"]),
    ("summary", &["smr"]),
    ("testing", &["tstng"]),
    ("update", &["apdt"]),
    ("upload", &["apld"]),
    ("website", &["vbst"]),
];

/// A word's consonants, with a vowel at its start as "a" or "i": sounds Hindi's model mixes up are written alike.
fn bones(word: &str) -> String {
    let roman = romanize(word, true, false).to_lowercase();
    let mut out = String::new();
    let mut letters = roman.chars().peekable();
    while let Some(c) = letters.next() {
        let next = letters.peek().copied();
        let c = match (c, next) {
            ('a' | 'o' | 'u', _) if out.is_empty() => 'a',
            ('i' | 'e', _) if out.is_empty() => 'i',
            ('a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'h', _) => continue,
            ('p', Some('h')) => 'f',
            ('w', _) => 'v',
            ('z', _) => 'j',
            ('q', _) => 'k',
            (c, _) => c,
        };
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// Words told by more than their consonants: "manual" has those of monli too, "costume" custom's, and "variation"
/// version's, and "charity" chart's.
const HEARD: [(&str, &str); 8] = [
    ("चरटी", "charity"),
    ("चैरटी", "charity"),
    ("चेरटी", "charity"),
    ("मोनली", "monthly"),
    ("मोन्ली", "monthly"),
    ("मोंली", "monthly"),
    ("कॉस्ट्यूम", "costume"),
    ("वर्शन", "version"),
];

/// Letters for sounds English hasn't: a word with one is Hindi's own. Its d is always ड.
const NOT_ENGLISH: [char; 7] = ['ख', 'घ', 'ढ', 'ण', 'द', 'ध', 'भ'];

/// The English word from work a Devanagari `word` is a misspelling of.
pub fn work_word(word: &str) -> Option<&'static str> {
    if !word.chars().all(|c| script_of(c) == Some(Script::Devanagari)) || zipf(word, Language::Hindi) > KNOWN {
        return None;
    }
    if let Some((_, english)) = HEARD.iter().find(|(heard, _)| *heard == word) {
        return Some(english);
    }
    if word.contains(NOT_ENGLISH) {
        return None;
    }
    let bones = bones(word);
    WORDS.iter().find(|(_, heard)| heard.contains(&bones.as_str())).map(|(english, _)| *english)
}

/// How common a word may be in Hindi and still be a misspelling: on the list at all, it's a word.
const KNOWN: f32 = 0.;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_from_work_are_found_however_hindi_spelled_them() {
        for (heard, english) in [
            ("डेप्ली", "deploy"),
            ("डेप्लो", "deploy"),
            ("कारेंसी", "currency"),
            ("आर्टिफेक्ट", "artifact"),
            ("मोंथली", "monthly"),
            ("मोनली", "monthly"),
            ("डोनेटे", "donate"),
            ("डेफ्रेस", "refresh"),
            ("अपडते", "update"),
        ] {
            assert_eq!(work_word(heard), Some(english), "{heard}");
        }
    }

    #[test]
    fn hindis_own_words_stay() {
        // near "domain", "donate", "layout", "manual" isn't "monthly", and two that are on Hindi's list
        for own in ["धुमाएँ", "देंता", "लती", "मैन्युअली", "मनाली", "दिमाग"]
        {
            assert_eq!(work_word(own), None, "{own}");
        }
        assert_eq!(work_word("deploy"), None, "already in English");
    }
}
