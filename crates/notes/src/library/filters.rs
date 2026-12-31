// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/main/library/filters.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).
// Its tests are ported from app/test/libraryFilters.test.ts.

//! Dates and people read out of a question in plain code, no model: they narrow which meetings are searched before
//! anything else. English words only for now; a question in another language is searched whole.
//! Dates are whole local days (weeks start on Monday), since a meeting's date is the day in its title.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::day::{Day, MONTHS, WEEKDAYS};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    /// Meetings from this day, up to but not including `to`.
    pub from: Option<Day>,
    pub to: Option<Day>,
    /// Full names the question mentions.
    pub people: Vec<String>,
    /// The question without its date words, for the word search.
    pub rest: String,
}

/// first names that are also everyday words: a person only when written with a capital
const EVERYDAY: [&str; 34] = [
    "will", "may", "mark", "bill", "june", "april", "august", "art", "grace", "hope", "joy", "rose", "max", "sky",
    "dawn", "faith", "frank", "pat", "sue", "ray", "rob", "jack", "chase", "drew", "gene", "guy", "lane", "skip",
    "sunny", "summer", "river", "page", "wade", "win",
];

fn short(m: &str) -> &str {
    &m[..3]
}

fn monday(t: Day) -> Day {
    t.plus(-(((t.weekday() + 6) % 7) as i64))
}

type Range = Option<(Day, Day)>;
type Rule = (Regex, fn(&Captures, Day) -> Range);

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    let shorts: Vec<&str> = MONTHS.iter().map(|m| short(m)).filter(|s| *s != "may").collect();
    let month = format!(
        r"(?i)\b(?:(?:in|during|from|of|since|last) )?({}|{})\b(?: (\d{{1,2}})(?:st|nd|rd|th)?\b)?",
        MONTHS.join("|"),
        shorts.join("|")
    );
    let weekday = format!(r"(?i)\b(?:(on|last) )?({})(?:'s)?\b", WEEKDAYS.join("|"));
    vec![
        (Regex::new(r"(?i)\b(?:in |over |during )?the (?:past|last) (\d{1,3}) days\b").unwrap(), |m, now| {
            Some((now.plus(-m[1].parse::<i64>().ok()?), now.plus(1)))
        }),
        (Regex::new(r"(?i)\btoday\b|\bthis (?:morning|afternoon|evening)\b").unwrap(), |_, now| {
            Some((now, now.plus(1)))
        }),
        (Regex::new(r"(?i)\byesterday\b").unwrap(), |_, now| Some((now.plus(-1), now))),
        (Regex::new(r"(?i)\b(this|last|past) week\b").unwrap(), |m, now| {
            let start = monday(now);
            Some(if m[1].eq_ignore_ascii_case("this") { (start, start.plus(7)) } else { (start.plus(-7), start) })
        }),
        (Regex::new(r"(?i)\b(this|last|past) month\b").unwrap(), |m, now| {
            let (y, mo, _) = now.to_civil();
            let mo = mo as i64;
            Some(if m[1].eq_ignore_ascii_case("this") {
                (Day::month_start(y, mo), Day::month_start(y, mo + 1))
            } else {
                (Day::month_start(y, mo - 1), Day::month_start(y, mo))
            })
        }),
        // a month: after in/during/from/of/since/last, or with a day number ("October 12"); never "may" on its own
        (Regex::new(&month).unwrap(), |m, now| {
            let word = m[1].to_lowercase();
            let lead = m[0].to_lowercase();
            let named = ["in ", "during ", "from ", "of ", "since ", "last "].iter().any(|w| lead.starts_with(w));
            // "may" and short names ("oct", "jan") alone are too often something else
            let is_short = word.len() == 3 && word != "may";
            if !named && m.get(2).is_none() && (word == "may" || is_short) {
                return None;
            }
            let mo = MONTHS.iter().position(|x| *x == word || short(x) == word)? as i64 + 1;
            let (y, now_mo, _) = now.to_civil();
            // a month still to come this year means last year's
            let y = if mo > now_mo as i64 { y - 1 } else { y };
            if let Some(d) = m.get(2) {
                let day = Day::from_civil(y, mo as u32, d.as_str().parse().ok()?)?;
                return Some((day, day.plus(1)));
            }
            Some((Day::month_start(y, mo), Day::month_start(y, mo + 1)))
        }),
        (Regex::new(&weekday).unwrap(), |m, now| {
            let want = WEEKDAYS.iter().position(|w| m[2].eq_ignore_ascii_case(w))?;
            let mut back = (now.weekday() + 7 - want) % 7;
            if back == 0 && m.get(1).is_some_and(|l| l.as_str().eq_ignore_ascii_case("last")) {
                back = 7;
            }
            let day = now.plus(-(back as i64));
            Some((day, day.plus(1)))
        }),
    ]
});

static BEFORE_MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+([?.!,])").unwrap());
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// Whether `word` is in `text` as a whole word (no letter or digit right before or after it).
pub fn has_word(text: &str, word: &str, ignore_case: bool) -> bool {
    let (text, word) =
        if ignore_case { (text.to_lowercase(), word.to_lowercase()) } else { (text.into(), word.into()) };
    if word.is_empty() {
        return false;
    }
    text.match_indices(&word).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// names: everyone known from the meetings (seen speaking), as full names
pub fn parse_filters(question: &str, today: Day, names: &[String]) -> Filters {
    let mut rest = question.to_string();
    let mut range: Range = None;
    for (re, to_range) in RULES.iter() {
        let Some((whole, found)) = re.captures(&rest).map(|m| (m[0].to_string(), to_range(&m, today))) else {
            continue;
        };
        let Some(found) = found else { continue };
        range = range.or(Some(found));
        rest = rest.replacen(&whole, " ", 1);
    }
    let rest = BEFORE_MARK.replace_all(&rest, "$1");
    let rest = SPACES.replace_all(&rest, " ").trim().to_string();

    let mut people: Vec<String> = Vec::new();
    for name in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
        if people.iter().any(|p| p == name) {
            continue;
        }
        let first = name.split_whitespace().next().unwrap_or(name);
        // a two-letter first name (Bo, Al) or an everyday word (Will) only with its capital
        let exact = EVERYDAY.contains(&first.to_lowercase().as_str()) || first.chars().count() < 3;
        if has_word(question, name, true) || (first.chars().count() >= 2 && has_word(question, first, !exact)) {
            people.push(name.to_string());
        }
    }
    // in the order the question names them
    let lower = question.to_lowercase();
    let at = |n: &String| lower.find(&n.split_whitespace().next().unwrap_or("").to_lowercase()).unwrap_or(usize::MAX);
    people.sort_by_key(at);
    let (from, to) = range.map_or((None, None), |(f, t)| (Some(f), Some(t)));
    Filters { from, to, people, rest }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Wednesday 4 November 2026
    fn now() -> Day {
        Day::from_civil(2026, 11, 4).unwrap()
    }
    fn day(y: i64, m: u32, d: u32) -> Option<Day> {
        Day::from_civil(y, m, d)
    }
    fn f(q: &str) -> Filters {
        let names: Vec<String> =
            ["Tarun Shah", "Ann Lee", "Ann Smith", "Will Ford", "Bo Park"].iter().map(|s| s.to_string()).collect();
        parse_filters(q, now(), &names)
    }
    fn range(q: &str) -> (Option<Day>, Option<Day>) {
        let x = f(q);
        (x.from, x.to)
    }

    #[test]
    fn today_yesterday_this_week_last_week_this_month_last_month() {
        assert_eq!(range("what did we say today?"), (day(2026, 11, 4), day(2026, 11, 5)));
        assert_eq!(range("Yesterday"), (day(2026, 11, 3), day(2026, 11, 4)));
        // weeks start on Monday
        assert_eq!(range("my to-dos this week"), (day(2026, 11, 2), day(2026, 11, 9)));
        assert_eq!(range("what happened last week"), (day(2026, 10, 26), day(2026, 11, 2)));
        assert_eq!(range("decisions this month"), (day(2026, 11, 1), day(2026, 12, 1)));
        assert_eq!(range("decisions last month"), (day(2026, 10, 1), day(2026, 11, 1)));
    }

    #[test]
    fn a_month_by_name_this_year_or_last_year_when_it_has_not_come_yet_and_a_day_of_it() {
        assert_eq!(range("what did Bo say in October?"), (day(2026, 10, 1), day(2026, 11, 1)));
        assert_eq!(range("the plan from december"), (day(2025, 12, 1), day(2026, 1, 1)));
        assert_eq!(range("notes from October 12"), (day(2026, 10, 12), day(2026, 10, 13)));
        // "may" as a word is not a month
        assert_eq!(f("may I see the budget?").from, None);
    }

    #[test]
    fn a_weekday_is_the_latest_one_today_included_and_last_leaves_today_out() {
        assert_eq!(range("on Monday"), (day(2026, 11, 2), day(2026, 11, 3)));
        assert_eq!(range("Wednesday's standup"), (day(2026, 11, 4), day(2026, 11, 5)));
        assert_eq!(range("last wednesday"), (day(2026, 10, 28), day(2026, 10, 29)));
    }

    #[test]
    fn the_last_few_days() {
        assert_eq!(range("in the past 3 days"), (day(2026, 11, 1), day(2026, 11, 5)));
        assert_eq!(range("over the last 10 days"), (day(2026, 10, 25), day(2026, 11, 5)));
    }

    #[test]
    fn takes_the_date_words_out_of_what_is_searched_for() {
        assert_eq!(f("what did we decide about pricing last week?").rest, "what did we decide about pricing?");
        assert_eq!(f("pricing").from, None);
    }

    #[test]
    fn people_by_full_name_or_first_name_any_case_with_or_without_an_s() {
        assert_eq!(f("what did Tarun Shah say about pricing?").people, ["Tarun Shah"]);
        assert_eq!(f("tarun's take on pricing").people, ["Tarun Shah"]);
        assert_eq!(f("what did Ann think?").people, ["Ann Lee", "Ann Smith"]);
        assert_eq!(f("meetings with Bo and Tarun").people, ["Bo Park", "Tarun Shah"]);
    }

    #[test]
    fn a_first_name_that_is_an_everyday_word_counts_only_when_written_with_a_capital() {
        assert!(f("will we ship on time?").people.is_empty());
        assert_eq!(f("what did Will say?").people, ["Will Ford"]);
    }
}
