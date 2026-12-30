// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Voices remembered from one meeting to the next: a name, and the average of that person's voiceprints. A name comes
//! from the call's window or from the person naming a speaker; a later meeting's unnamed voice that sounds clearly like
//! one of them takes the name. Only numbers worked out from the sound are kept, never the sound, and only on this
//! computer. Every rule fails towards "Speaker 2", never a wrong name.

use std::collections::HashMap;

/// A voice is someone remembered when its print is this close to theirs (cosine). On two real calls of 21 December
/// 2026 (examples/voices_known.rs): one person's halves of a call 0.95, the same person a Slack huddle apart from a
/// Meet call 0.88, different people 0.07 to 0.48.
const SAME: f32 = 0.70;
/// and closer than to anyone else by this much: two people who sound alike name neither.
const APART: f32 = 0.08;
/// A voice needs this much speech, 8 s, to be remembered or recognised: a few words make a poor print.
pub const ENOUGH_MS: u64 = 8_000;
/// How many meetings' worth of a person a print stands for, at most: newer ones still move it.
const MOST_WEIGHT: u32 = 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct KnownVoices {
    /// Each person's name, print at unit length, and how many meetings it was made from.
    people: Vec<(String, Vec<f32>, u32)>,
}

impl KnownVoices {
    /// From the file's text: `name<TAB>meetings<TAB>number,number,…` on each line. A line that isn't that is skipped.
    pub fn parse(text: &str) -> Self {
        let people = text
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\t');
                let name = crate::names::clean(fields.next()?)?;
                let weight = fields.next()?.trim().parse().ok()?;
                let print: Vec<f32> =
                    fields.next()?.split(',').map(|n| n.trim().parse().ok()).collect::<Option<_>>()?;
                (!print.is_empty() && fields.next().is_none()).then_some((name, print, weight))
            })
            .collect();
        Self { people }
    }

    pub fn to_text(&self) -> String {
        self.people
            .iter()
            .map(|(name, print, weight)| {
                let numbers: Vec<String> = print.iter().map(|n| format!("{n:.5}")).collect();
                format!("{name}\t{weight}\t{}\n", numbers.join(","))
            })
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.people.is_empty()
    }

    pub fn len(&self) -> usize {
        self.people.len()
    }

    /// Takes in one meeting's print of someone: their print moves towards it.
    pub fn learn(&mut self, name: &str, print: &[f32]) {
        let Some(print) = unit(print) else { return };
        match self.people.iter_mut().find(|(known, ..)| known == name) {
            Some((_, known, weight)) if known.len() == print.len() => {
                let w = *weight as f32;
                let mixed: Vec<f32> = known.iter().zip(&print).map(|(k, p)| (k * w + p) / (w + 1.)).collect();
                *known = unit(&mixed).unwrap_or(print);
                *weight = (*weight + 1).min(MOST_WEIGHT);
            }
            Some((_, known, weight)) => (*known, *weight) = (print, 1),
            None => self.people.push((name.to_string(), print, 1)),
        }
    }

    /// Forgets a name learned from one meeting only, as when it turned out to be the wrong one there. One heard in
    /// several stays: one wrong meeting doesn't undo the rest.
    pub fn forget_if_new(&mut self, name: &str) {
        self.people.retain(|(known, _, weight)| known != name || *weight > 1);
    }

    /// Who this print is, if it's clearly one person remembered.
    pub fn recognise(&self, print: &[f32]) -> Option<&str> {
        let print = unit(print)?;
        let mut close: Vec<(f32, &str)> = self
            .people
            .iter()
            .filter(|(_, known, _)| known.len() == print.len())
            .map(|(name, known, _)| (dot(known, &print), name.as_str()))
            .collect();
        close.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (best, name) = *close.first()?;
        let next = close.get(1).map_or(-1., |(score, _)| *score);
        (best >= SAME && best - next >= APART).then_some(name)
    }

    /// Names for unnamed voices: each voice's print, in order, gets the person it clearly is, if any. A name already
    /// in use, or that two voices would both get, goes to neither.
    pub fn names_for(&self, prints: &[Option<Vec<f32>>], taken: &[String]) -> Vec<Option<String>> {
        let found: Vec<Option<&str>> =
            prints.iter().map(|print| print.as_deref().and_then(|print| self.recognise(print))).collect();
        let mut times: HashMap<&str, usize> = HashMap::new();
        for name in found.iter().flatten() {
            *times.entry(name).or_default() += 1;
        }
        found
            .into_iter()
            .map(|name| {
                let name = name?;
                (times[name] == 1 && !taken.iter().any(|t| t == name)).then(|| name.to_string())
            })
            .collect()
    }
}

/// A voice's two halves must be this alike to be one person: one person's halves of a real call were 0.95, and a
/// voice that was two people taken for one 0.41.
const STEADY: f32 = 0.80;

/// A voice's print when it's plainly one person: the average of its lines' prints, in order, if the first half's
/// and the second half's agree. None for too little speech to tell, or two people taken for one.
pub fn steady(prints: &[(&[f32], u64)]) -> Option<Vec<f32>> {
    let total: u64 = prints.iter().map(|(_, ms)| ms).sum();
    let mut so_far = 0;
    let half = prints
        .iter()
        .position(|(_, ms)| {
            so_far += ms;
            so_far * 2 >= total
        })
        .map_or(prints.len(), |at| at + 1);
    let (first, second) = prints.split_at(half);
    let enough = |part: &[(&[f32], u64)]| part.iter().map(|(_, ms)| ms).sum::<u64>() * 2 >= ENOUGH_MS;
    if !enough(first) || !enough(second) {
        return None;
    }
    let (a, b) = (mean(first)?, mean(second)?);
    (dot(&a, &b) >= STEADY).then(|| mean(prints)).flatten()
}

/// The average of several lines' prints, each counted by how long its line is; None for too little speech.
pub fn average(prints: &[(&[f32], u64)]) -> Option<Vec<f32>> {
    let total: u64 = prints.iter().map(|(_, ms)| ms).sum();
    let size = prints.first()?.0.len();
    if total < ENOUGH_MS || prints.iter().any(|(print, _)| print.len() != size) {
        return None;
    }
    mean(prints)
}

fn mean(prints: &[(&[f32], u64)]) -> Option<Vec<f32>> {
    let size = prints.first()?.0.len();
    if prints.iter().any(|(print, _)| print.len() != size) {
        return None;
    }
    let mut sum = vec![0f32; size];
    for (print, ms) in prints {
        for (s, p) in sum.iter_mut().zip(print.iter()) {
            *s += p * *ms as f32;
        }
    }
    unit(&sum)
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn unit(print: &[f32]) -> Option<Vec<f32>> {
    let length = dot(print, print).sqrt();
    (length.is_finite() && length > 0.).then(|| print.iter().map(|n| n / length).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up voice: mostly its own direction, a little of the others'.
    fn voice(n: usize) -> Vec<f32> {
        (0..8).map(|i| if i == n { 1. } else { 0.1 }).collect()
    }

    fn near(n: usize, by: f32) -> Vec<f32> {
        let mut print = voice(n);
        print[(n + 1) % 8] += by;
        print
    }

    #[test]
    fn a_voice_heard_before_is_named_and_a_new_one_isnt() {
        let mut known = KnownVoices::default();
        known.learn("Riley Chen", &voice(0));
        known.learn("Ana Ruiz", &voice(1));
        assert_eq!(known.recognise(&near(0, 0.3)), Some("Riley Chen"));
        assert_eq!(known.recognise(&voice(5)), None, "someone new");
        // halfway between two people: neither
        let between: Vec<f32> = voice(0).iter().zip(voice(1)).map(|(a, b)| a + b).collect();
        assert_eq!(known.recognise(&between), None);
    }

    #[test]
    fn it_keeps_between_runs_and_moves_with_each_meeting() {
        let mut known = KnownVoices::default();
        known.learn("Riley Chen", &voice(0));
        known.learn("Riley Chen", &near(0, 0.5));
        let again = KnownVoices::parse(&known.to_text());
        assert_eq!(again.len(), 1);
        assert_eq!(again.recognise(&near(0, 0.25)), Some("Riley Chen"));
        assert!(KnownVoices::parse("broken\nRiley\tx\t1,2\nAna\t1\t\n").is_empty());
        let mut wrong = again;
        wrong.forget_if_new("Riley Chen");
        assert_eq!(wrong.len(), 1, "heard in two meetings");
        wrong.learn("Ana Ruiz", &voice(3));
        wrong.forget_if_new("Ana Ruiz");
        assert_eq!(wrong.len(), 1);
    }

    #[test]
    fn a_name_goes_to_one_voice_only_and_never_to_one_already_there() {
        let mut known = KnownVoices::default();
        known.learn("Riley Chen", &voice(0));
        known.learn("Ana Ruiz", &voice(1));
        let prints = [Some(near(0, 0.2)), Some(near(0, 0.3)), Some(voice(1)), None];
        assert_eq!(known.names_for(&prints, &[]), [None, None, Some("Ana Ruiz".into()), None], "two sound like Riley");
        assert_eq!(known.names_for(&[Some(voice(1))], &["Ana Ruiz".into()]), [None]);
    }

    #[test]
    fn two_people_taken_for_one_make_no_print() {
        let (riley, ana) = (voice(0), voice(1));
        let one: Vec<(&[f32], u64)> = vec![(&riley, 3_000), (&riley, 3_000), (&riley, 3_000), (&riley, 3_000)];
        assert!(steady(&one).is_some());
        let two: Vec<(&[f32], u64)> = vec![(&riley, 3_000), (&riley, 3_000), (&ana, 3_000), (&ana, 3_000)];
        assert_eq!(steady(&two), None);
        assert_eq!(steady(&one[..2]), None, "too little to tell");
    }

    #[test]
    fn a_few_words_make_no_print() {
        let one = voice(0);
        assert_eq!(average(&[(&one, 3_000)]), None);
        let two = voice(1);
        let both = average(&[(&one, 6_000), (&two, 2_000)]).unwrap();
        assert!(both[0] > both[1] && (dot(&both, &both) - 1.).abs() < 1e-5);
    }
}
