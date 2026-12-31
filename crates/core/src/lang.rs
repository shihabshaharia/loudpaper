// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The languages the app understands, and the text helpers that have to work in all of them.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    English,
    Bangla,
    Hindi,
}

impl Language {
    pub const ALL: [Language; 3] = [Language::English, Language::Bangla, Language::Hindi];
}

/// A character that belongs to a word.
///
/// `char::is_alphanumeric` covers Bangla and Devanagari letters, digits and most vowel signs, but not the hasanta or
/// virama (্ ्) or the nukta (় ़), which sit inside ordinary words, nor the joiners some keyboards and models put between
/// them.
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(
            c,
            '\u{0300}'..='\u{036F}' | '\u{093C}' | '\u{094D}' | '\u{09BC}' | '\u{09CD}' | '\u{200C}' | '\u{200D}'
        )
}

pub fn has_bangla(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{0980}'..='\u{09FF}'))
}

/// Hindi's script. The danda (।) is left out: Bangla uses it too.
pub fn has_devanagari(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{0900}'..='\u{0963}' | '\u{0966}'..='\u{097F}'))
}

/// A sign that only belongs after a consonant: a vowel sign, the hasanta or virama, or the nukta. Bangla's ং ঃ ঁ and
/// Devanagari's ं ः ँ are left out, since they also follow vowels.
fn after_consonant_only(c: char) -> bool {
    matches!(c, '\u{09BC}' | '\u{09BE}'..='\u{09CD}' | '\u{09D7}' | '\u{093C}' | '\u{093E}'..='\u{094D}' | '\u{0955}'..='\u{0957}')
}

fn is_indic_vowel(c: char) -> bool {
    matches!(c, '\u{0985}'..='\u{0994}' | '\u{0904}'..='\u{0914}')
}

fn is_vowel_sign(c: char) -> bool {
    matches!(c, '\u{09BE}'..='\u{09CC}' | '\u{09D7}' | '\u{093E}'..='\u{094C}' | '\u{0955}'..='\u{0957}')
}

/// Bangla or Hindi with no sign where it can't go, so no app draws one on a dotted circle (◌া). Speech models write
/// these now and then: a second vowel sign (বাংলাায়), a sign on a vowel (ইিশ) or at the start of a word (ুন). The first
/// sign is kept, and a sign with nothing to sit on is dropped.
pub fn repair_indic(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut before: Option<char> = None;
    for c in text.chars() {
        // ো and ৌ may come as two signs, ে then া or ৗ: one letter, so one sign
        let joined = match (before, c) {
            (Some('\u{09C7}'), '\u{09BE}') => Some('\u{09CB}'),
            (Some('\u{09C7}'), '\u{09D7}') => Some('\u{09CC}'),
            _ => None,
        };
        if let Some(joined) = joined {
            out.pop();
            out.push(joined);
            before = Some(joined);
            continue;
        }
        if after_consonant_only(c) {
            let fits = before.is_some_and(|b| {
                is_word_char(b) && !is_indic_vowel(b) && !(is_vowel_sign(b) && is_vowel_sign(c)) && !(b == c)
            });
            // a sign after a sign that isn't a vowel sign (the hasanta after ক্ষ, a nukta then a vowel sign) is fine
            let fits = fits && !(is_vowel_sign(c) && before.is_some_and(is_vowel_sign));
            if !fits {
                continue;
            }
        }
        out.push(c);
        before = Some(c);
    }
    out
}

/// One spelling for Bangla and Hindi text that looks the same but is encoded differently: য় can be one code point or
/// two, ো can be typed as ে + া. For comparing only, since it also drops invisible joiners, and Devanagari's nukta.
fn normalize_indic(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{09DC}' => out.push_str("\u{09A1}\u{09BC}"),
            '\u{09DD}' => out.push_str("\u{09A2}\u{09BC}"),
            '\u{09DF}' => out.push_str("\u{09AF}\u{09BC}"),
            '\u{09BE}' if out.ends_with('\u{09C7}') => {
                out.pop();
                out.push('\u{09CB}');
            }
            '\u{09D7}' if out.ends_with('\u{09C7}') => {
                out.pop();
                out.push('\u{09CC}');
            }
            '\u{200C}' | '\u{200D}' => {}
            // Devanagari, as loosely: with or without a nukta (आवाज़, आवाज), and the moon or the dot (हूँ, हूं)
            '\u{093C}' => {}
            '\u{0958}'..='\u{095F}' => out.push(['क', 'ख', 'ग', 'ज', 'ड', 'ढ', 'फ', 'य'][c as usize - 0x0958]),
            '\u{0929}' => out.push('न'),
            '\u{0931}' => out.push('र'),
            '\u{0934}' => out.push('ळ'),
            '\u{0901}' => out.push('\u{0902}'),
            _ => out.push(c),
        }
    }
    out
}

/// Text reduced to what matters when comparing phrases: lower case, no punctuation, single spaces.
pub fn match_key(text: &str) -> String {
    let spaced: String = normalize_indic(text)
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\'' | '’' | '‘'))
        .map(|c| if is_word_char(c) { c } else { ' ' })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_with_nothing_to_sit_on_go() {
        assert_eq!(repair_indic("বাংলাায় কিো হিন্দিে ুন ইিশ"), "বাংলায় কি হিন্দি ন ইশ");
        assert_eq!(repair_indic("हीा कोौथा यूनीिकोड"), "ही कोथा यूनीकोड");
        // as they should be: joined letters, য় spelled two ways, a dot or moon after a vowel sign, র‍্যাব
        for fine in ["ক্ষমা", "য়ে", "য়ে", "বাংলায়", "নিঃশ্বাস", "চাঁদ", "র\u{200D}্যাব", "नहीं", "हूँ", "क्योंकि", "ज़्यादा"]
        {
            assert_eq!(repair_indic(fine), fine);
        }
        assert_eq!(repair_indic("okay ভাই, meeting টা"), "okay ভাই, meeting টা");
        // ো and ৌ in two parts are one letter, not a doubled sign
        assert_eq!(repair_indic("ক\u{09C7}\u{09BE}ন ক\u{09C7}\u{09D7}"), "কোন কৌ");
    }

    #[test]
    fn keys_ignore_case_and_punctuation() {
        assert_eq!(match_key("  Send it. "), "send it");
        assert_eq!(match_key("Don’t, STOP!"), "dont stop");
    }

    #[test]
    fn bangla_words_stay_whole() {
        assert_eq!(match_key("শব্দ মুছে দাও।"), "শব্দ মুছে দাও");
        assert!("ক্লিক".chars().all(is_word_char));
    }

    #[test]
    fn bangla_spelled_two_ways_compares_equal() {
        // য় as one code point, and as য + nukta
        assert_eq!(match_key("পাঠি\u{09DF}ে"), match_key("পাঠি\u{09AF}\u{09BC}ে"));
        // ো as one sign, and as ে + া
        assert_eq!(match_key("খ\u{09CB}ল"), match_key("খ\u{09C7}\u{09BE}ল"));
    }

    #[test]
    fn hindi_words_stay_whole() {
        assert_eq!(match_key("स्क्रीन लॉक करो।"), "स्क्रीन लॉक करो");
        assert!("स्क्रीनशॉट".chars().all(is_word_char));
        assert!(has_devanagari("नई लाइन") && !has_devanagari("নতুন লাইন। Hello।"));
    }

    #[test]
    fn hindi_spelled_two_ways_compares_equal() {
        // ज़ as one code point, as ज + nukta, and without the nukta
        assert_eq!(match_key("आवा\u{095B}"), match_key("आवाज\u{093C}"));
        assert_eq!(match_key("आवाज\u{093C}"), match_key("आवाज"));
        // the moon and the dot
        assert_eq!(match_key("हू\u{0901}"), match_key("हू\u{0902}"));
    }
}
