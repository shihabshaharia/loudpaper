// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! A Mac where Cohere's model is there and won't load: English goes on with Parakeet. By itself in a file, as what
//! didn't load is remembered by the whole process.

use std::{fs, os::unix::fs::symlink, path::Path};
use voice_speech::{English, Models, Transcriber, read_wav};

#[test]
fn parakeet_reads_where_cohere_wont_load() {
    let here = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
    let parakeet = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8";
    let Some(samples) = read_wav(here.join(parakeet).join("test_wavs/0.wav").to_str().unwrap()) else { return };
    let root = std::env::temp_dir().join(format!("loudpaper-wont-load-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("cohere-transcribe-2.0-nano")).unwrap();
    fs::write(root.join("cohere-transcribe-2.0-nano/cohere-transcribe-2.0-nano-Q4_K_M.gguf"), "not a model").unwrap();
    symlink(here.join("silero_vad.onnx"), root.join("silero_vad.onnx")).unwrap();
    let models = Models::new(&root).with_english(English::Cohere);
    assert!(Transcriber::english(&models).is_err(), "nothing else to read with");
    symlink(here.join(parakeet), root.join(parakeet)).unwrap();
    let text = Transcriber::english(&models).unwrap().read(&samples, &[]);
    assert!(text.split_whitespace().count() > 5, "{text}");
    assert_eq!(models.english(), English::Parakeet, "and what was heard is judged as Parakeet's");
    fs::remove_dir_all(&root).unwrap();
}
