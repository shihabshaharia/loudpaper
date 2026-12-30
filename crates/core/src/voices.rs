// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Telling the voices on one side of a meeting apart, as it goes: each sentence's voiceprint joins the voice it's
//! most like, if it's alike enough, or starts a new one.
//!
//! Yogurt groups voices once a meeting ends, with spectral clustering (app/src/main/voices/cluster.ts); this is the
//! live first guess, so the notes can name speakers while they're being written.

/// How alike a sentence must be to a voice's average to be that person, tuned with `speakers_eval`: with 2 to 4 of
/// the Mac's voices taking turns, 99% of sentences went to the right one at 0.6 (88% at 0.5, 77% at 0.35).
pub const SAME_PERSON: f32 = 0.6;

#[derive(Debug, Default)]
pub struct Voices {
    /// Each voice's prints added up: its direction is the voice's average.
    sums: Vec<Vec<f32>>,
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn unit(v: &[f32]) -> Vec<f32> {
    let length = dot(v, v).sqrt();
    if length > 0. { v.iter().map(|x| x / length).collect() } else { v.to_vec() }
}

impl Voices {
    /// Which voice said a sentence with this print (at unit length), counting from 0 in the order they were heard.
    pub fn add(&mut self, print: &[f32], same_person: f32) -> usize {
        let print = unit(print);
        let best = self
            .sums
            .iter()
            .enumerate()
            .map(|(n, sum)| (n, dot(&unit(sum), &print)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, alike)| *alike >= same_person);
        match best {
            Some((n, _)) => {
                self.sums[n].iter_mut().zip(&print).for_each(|(s, p)| *s += p);
                n
            }
            None => {
                self.sums.push(print);
                self.sums.len() - 1
            }
        }
    }

    pub fn count(&self) -> usize {
        self.sums.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alike_prints_are_one_voice_and_different_ones_two() {
        let mut voices = Voices::default();
        assert_eq!(voices.add(&[1., 0., 0.], SAME_PERSON), 0);
        assert_eq!(voices.add(&[0.9, 0.2, 0.], SAME_PERSON), 0, "alike");
        assert_eq!(voices.add(&[0., 1., 0.], SAME_PERSON), 1, "different");
        assert_eq!(voices.add(&[0.1, 0.95, 0.1], SAME_PERSON), 1);
        assert_eq!(voices.add(&[2., 0.1, 0.], SAME_PERSON), 0, "length doesn't matter");
        assert_eq!(voices.count(), 2);
    }
}
