// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The voices Loudpaper remembers, in "Voices" beside the Meetings folder: `known.txt` with each person's print, and for
//! each meeting the print of every voice on its other side under what the notes call it, so naming "Speaker 2" later
//! teaches Loudpaper that voice too. Numbers worked out from the sound only, never the sound, and never logged with a name.

use std::{
    fs, io,
    path::{Path, PathBuf},
};
use voice_core::known_voices::KnownVoices;

/// `LOUDPAPER_VOICES`, or "Voices" beside the Meetings folder.
fn folder() -> Option<PathBuf> {
    match std::env::var_os("LOUDPAPER_VOICES") {
        Some(folder) => Some(folder.into()),
        None => Some(crate::meetings_window::folder()?.parent()?.join("Voices")),
    }
}

/// The meeting's own file of voices, by its notes' name: that stays when the notes are renamed or moved to a folder.
fn of_meeting(notes: &Path) -> Option<PathBuf> {
    let stem = notes.file_stem()?.to_string_lossy().into_owned();
    Some(folder()?.join(format!("{stem}.txt")))
}

pub fn known() -> KnownVoices {
    folder()
        .and_then(|f| fs::read_to_string(f.join("known.txt")).ok())
        .map_or_else(KnownVoices::default, |text| KnownVoices::parse(&text))
}

fn keep_known(known: &KnownVoices) -> io::Result<()> {
    let folder = folder().ok_or_else(|| io::Error::other("no folder for voices"))?;
    fs::create_dir_all(&folder)?;
    crate::meetings_window::notes::write_whole(&folder.join("known.txt"), &known.to_text())
}

/// Keeps a meeting's voices under what its notes call them, and takes in those the call named.
pub fn keep_meeting(notes: &Path, voices: &[(String, Vec<f32>)], learn: &[&str]) -> io::Result<()> {
    let path = of_meeting(notes).ok_or_else(|| io::Error::other("no folder for voices"))?;
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let text: String = voices
        .iter()
        .map(|(label, print)| {
            let numbers: Vec<String> = print.iter().map(|n| format!("{n:.5}")).collect();
            format!("{}\t{}\n", label.replace('\t', " "), numbers.join(","))
        })
        .collect();
    crate::meetings_window::notes::write_whole(&path, &text)?;
    if learn.is_empty() {
        return Ok(());
    }
    let mut known = known();
    for (label, print) in voices.iter().filter(|(label, _)| learn.contains(&label.as_str())) {
        known.learn(label, print);
    }
    keep_known(&known)
}

/// The voices kept with these notes, by what they're called there.
pub fn of_these(notes: &Path) -> Vec<(String, Vec<f32>)> {
    let Some(text) = of_meeting(notes).and_then(|path| fs::read_to_string(path).ok()) else { return Vec::new() };
    text.lines()
        .filter_map(|line| {
            let (label, numbers) = line.split_once('\t')?;
            let print = numbers.split(',').map(|n| n.trim().parse().ok()).collect::<Option<Vec<f32>>>()?;
            Some((label.to_string(), print))
        })
        .collect()
}

/// A speaker was named in the Meetings window: their voice is remembered under the new name, and an old name that
/// was this voice's by mistake is forgotten.
pub fn named(notes: &Path, from: &str, to: &str) -> io::Result<()> {
    let mut voices = of_these(notes);
    let Some(at) = voices.iter().position(|(label, _)| label == from) else { return Ok(()) };
    let print = voices[at].1.clone();
    voices[at].0 = to.to_string();
    let mut known = known();
    if known.recognise(&print) == Some(from) {
        known.forget_if_new(from);
    }
    known.learn(to, &print);
    keep_known(&known)?;
    keep_meeting(notes, &voices, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test, as it sets where voices go for the whole process.
    #[test]
    fn a_speaker_named_by_hand_is_known_in_the_next_meeting() {
        let folder = std::env::temp_dir().join(format!("loudpaper-voices-{}", std::process::id()));
        // SAFETY: only this test reads it
        unsafe { std::env::set_var("LOUDPAPER_VOICES", &folder) };
        let voice = |n: usize| (0..8).map(|i| if i == n { 1. } else { 0.1 }).collect::<Vec<f32>>();
        let notes = Path::new("/nowhere/Meeting 2026-12-21 10.00.md");
        keep_meeting(notes, &[("Speaker 2".into(), voice(0)), ("Riley Chen".into(), voice(1))], &["Riley Chen"])
            .unwrap();
        assert_eq!(known().recognise(&voice(1)), Some("Riley Chen"), "named by the call");
        assert_eq!(known().recognise(&voice(0)), None);
        named(notes, "Speaker 2", "Ana Ruiz").unwrap();
        assert_eq!(known().recognise(&voice(0)), Some("Ana Ruiz"));
        // Riley's voice was Dev all along
        named(notes, "Riley Chen", "Dev Patel").unwrap();
        assert_eq!(known().recognise(&voice(1)), Some("Dev Patel"));
        assert_eq!(known().len(), 2, "Riley forgotten");
        assert_eq!(of_these(notes)[0].0, "Ana Ruiz");
        fs::remove_dir_all(&folder).unwrap();
    }
}
