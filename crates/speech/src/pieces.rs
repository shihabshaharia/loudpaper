// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Splits a wake word into the word pieces the keyword model knows ("HEY SIRI" → "▁HE Y ▁S I RI").
//!
//! The model's `bpe.model` is, despite its name, a SentencePiece unigram model: every piece has a score, and the right
//! split is the one with the highest total.

use std::{collections::HashMap, fs, io, path::Path};

#[derive(Debug)]
pub struct Pieces {
    score: HashMap<String, f32>,
    longest: usize,
}

impl Pieces {
    pub fn load(model: &Path) -> io::Result<Self> {
        let bytes = fs::read(model)?;
        // ModelProto: field 1 is a piece, and in it field 1 is the text and field 2 the score
        let mut pieces = Vec::new();
        for (field, value) in fields(&bytes).ok_or(io::ErrorKind::InvalidData)? {
            if field != 1 {
                continue;
            }
            let (mut text, mut score) = (None, 0.0);
            for (field, value) in fields(value).ok_or(io::ErrorKind::InvalidData)? {
                match field {
                    1 => text = std::str::from_utf8(value).ok(),
                    2 => score = value.try_into().map(f32::from_le_bytes).unwrap_or(0.0),
                    _ => {}
                }
            }
            // <blk> and the like are not text
            if let Some(text) = text.filter(|t| !t.starts_with('<')) {
                pieces.push((text.to_string(), score));
            }
        }
        Ok(Self::new(pieces))
    }

    fn new(pieces: impl IntoIterator<Item = (String, f32)>) -> Self {
        let score: HashMap<_, _> = pieces.into_iter().collect();
        let longest = score.keys().map(|p| p.chars().count()).max().unwrap_or(0);
        Self { score, longest }
    }

    /// `None` when the phrase has a character the model never learned: this one knows English letters only.
    pub fn split(&self, phrase: &str) -> Option<Vec<String>> {
        let mut pieces = Vec::new();
        for word in phrase.to_uppercase().split_whitespace() {
            pieces.extend(self.split_word(word)?);
        }
        (!pieces.is_empty()).then_some(pieces)
    }

    fn split_word(&self, word: &str) -> Option<Vec<String>> {
        let letters: Vec<char> = std::iter::once('▁').chain(word.chars()).collect();
        // best[end]: the highest total for the first `end` letters, and where its last piece starts
        let mut best: Vec<Option<(f32, usize)>> = vec![None; letters.len() + 1];
        best[0] = Some((0.0, 0));
        for end in 1..=letters.len() {
            for start in end.saturating_sub(self.longest)..end {
                let Some((before, _)) = best[start] else { continue };
                let piece: String = letters[start..end].iter().collect();
                let Some(score) = self.score.get(&piece) else { continue };
                if best[end].is_none_or(|(total, _)| before + score > total) {
                    best[end] = Some((before + score, start));
                }
            }
        }
        let mut pieces = Vec::new();
        let mut end = letters.len();
        while end > 0 {
            let (_, start) = best[end]?;
            pieces.push(letters[start..end].iter().collect());
            end = start;
        }
        pieces.reverse();
        Some(pieces)
    }
}

/// The fields of a protobuf message: number and raw bytes. `None` when it isn't one.
fn fields(mut bytes: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    fn varint(bytes: &mut &[u8]) -> Option<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = bytes.split_first()?;
            *bytes = rest;
            value |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Some(value);
            }
        }
        None
    }
    let mut out = Vec::new();
    while !bytes.is_empty() {
        let key = varint(&mut bytes)?;
        let length = match key & 7 {
            0 => {
                varint(&mut bytes)?;
                0
            }
            1 => 8,
            2 => usize::try_from(varint(&mut bytes)?).ok()?,
            5 => 4,
            _ => return None,
        };
        let (value, rest) = bytes.split_at_checked(length)?;
        bytes = rest;
        out.push((key >> 3, value));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(list: &[(&str, f32)]) -> Pieces {
        Pieces::new(list.iter().map(|(p, s)| (p.to_string(), *s)))
    }

    #[test]
    fn picks_the_split_with_the_best_total() {
        let p = pieces(&[("▁", -3.0), ("▁A", -2.0), ("A", -3.0), ("B", -3.0), ("C", -3.0), ("AB", -2.5), ("BC", -4.0)]);
        assert_eq!(p.split("abc").expect("known letters"), ["▁A", "BC"]);
        assert_eq!(p.split("a ab").expect("known letters"), ["▁A", "▁A", "B"]);
    }

    #[test]
    fn refuses_letters_the_model_does_not_know() {
        let p = pieces(&[("▁", -1.0), ("A", -1.0)]);
        assert!(p.split("আমি").is_none());
        assert!(p.split("  ").is_none());
    }

    #[test]
    fn a_broken_file_is_refused() {
        assert!(fields(&[0x0a, 0xff]).is_none());
        assert!(fields(&[0x0f]).is_none());
    }

    /// The model ships phrases already split by its own tokenizer: ours has to agree.
    #[test]
    #[ignore = "needs models/"]
    fn agrees_with_the_models_own_tokenizer() {
        let dir =
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../models/sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01");
        let p = Pieces::load(Path::new(&format!("{dir}/bpe.model"))).expect("bpe.model");
        for file in ["keywords.txt", "test_wavs/test_keywords.txt"] {
            for line in fs::read_to_string(format!("{dir}/{file}")).expect(file).lines().filter(|l| !l.is_empty()) {
                let phrase = line.replace(' ', "").replace('▁', " ");
                assert_eq!(p.split(&phrase).expect("known letters").join(" "), line.trim());
            }
        }
    }
}
