// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Checks against the real models. Run `scripts/fetch-models.sh compare`, then `cargo test -- --ignored`.

use std::path::Path;
use voice_speech::{Error, Heard, Listener, Models, Parakeet, Spotter, Transcriber};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../models");
const KEYWORDS: &str = "sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01";

fn wav(path: &str) -> Vec<f32> {
    let path = Path::new(ROOT).join(path);
    let wave = sherpa_onnx::Wave::read(path.to_str().expect("utf-8 path")).expect("a WAV file");
    assert_eq!(wave.sample_rate(), voice_speech::SAMPLE_RATE);
    wave.samples().to_vec()
}

fn wakes(word: &str, file: &str) -> bool {
    let mut listener = Listener::new(&Models::new(ROOT), Some(word)).expect("a listener");
    let mut samples = wav(&format!("{KEYWORDS}/test_wavs/{file}"));
    samples.extend([0.0; 16_000]);
    samples.chunks(1_600).any(|c| listener.push(c).iter().any(|h| matches!(h, Heard::WakeWord { .. })))
}

#[test]
#[ignore = "needs models/"]
fn any_phrase_can_be_the_wake_word() {
    assert!(wakes("light up", "0.wav"));
    assert!(wakes("lovely child", "1.wav"));
    assert!(!wakes("lovely child", "0.wav"));
    assert!(!wakes("hey siri", "1.wav"));
}

#[test]
#[ignore = "needs models/"]
fn bangla_script_wake_words_are_refused() {
    let result = Listener::new(&Models::new(ROOT), Some("হ্যালো"));
    assert!(matches!(result, Err(Error::WakeWordUnsupported(_))));
}

#[test]
#[ignore = "needs models/"]
fn silence_is_not_a_sentence() {
    let mut listener = Listener::new(&Models::new(ROOT), None).expect("a listener");
    let mut heard = listener.push(&vec![0.0; 16_000 * 5]);
    heard.extend(listener.finish());
    assert_eq!(heard, []);
    assert_eq!(
        Transcriber::parakeet(&Models::new(ROOT), Parakeet::V2English).expect("parakeet").read(&vec![0.0; 16_000], &[]),
        ""
    );
}

#[test]
fn a_missing_model_is_an_error_not_a_crash() {
    assert!(matches!(Listener::new(&Models::new("/nowhere"), None), Err(Error::ModelMissing(_))));
    assert!(matches!(
        Transcriber::parakeet(&Models::new("/nowhere"), Parakeet::V2English),
        Err(Error::ModelMissing(_))
    ));
}

/// What one of the Mac's own voices sounds like saying `script`.
#[cfg(target_os = "macos")]
fn spoken(voice: &str, script: &str) -> Vec<f32> {
    // tests run side by side, some with the same voice
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("voice-app-test-{voice}-{}-{n}.wav", std::process::id()));
    let mut say = std::process::Command::new("say");
    say.args(["-v", voice, "--data-format=LEI16@16000", "-o"]).arg(&file).arg(script);
    assert!(say.status().expect("say").success());
    let samples = wav(file.to_str().expect("utf-8 path"));
    let _ = std::fs::remove_file(&file);
    samples
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs models/"]
fn hints_get_names_right_and_nothing_else_wrong() {
    let transcriber = Transcriber::parakeet(&Models::new(ROOT), Parakeet::V2English).expect("parakeet");
    // the last two can't be spelled by the model, and mustn't take the others down with them
    let hints = ["Niamh", "Frigade", "PostHog", "Claude", "ঢাকা", "either/or"].map(String::from);
    let name = spoken("Rishi", "Please send the notes to Niamh today.");
    assert_ne!(transcriber.read(&name, &[]), "Please send the notes to Niamh today.");
    assert_eq!(transcriber.read(&name, &hints), "Please send the notes to Niamh today.");
    let plain = spoken("Samantha", "I have been out all day, so the post is still on the hall floor.");
    assert_eq!(transcriber.read(&plain, &hints), transcriber.read(&plain, &[]));
    for half_seconds in 1..20 {
        let silence = vec![0.0; 8_000 * half_seconds];
        assert_eq!(transcriber.read(&silence, &hints), "");
        // and in a pause before someone starts
        let late = [silence, plain.clone()].concat();
        assert_eq!(transcriber.read(&late, &hints), transcriber.read(&plain, &[]), "after {half_seconds} half seconds");
    }
    let quiet: Vec<f32> = spoken("Samantha", "Yes.").iter().map(|s| s * 0.02).collect();
    assert_eq!(transcriber.read(&quiet, &hints), "Yes.", "a quiet word still counts");
}

/// Speaks a script with the Mac's own voice and follows it from sound to action, the way hands-free mode does: the
/// silence filter cuts sentences, the speech model reads them with the wake word as a hint, and the text decides.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs models/"]
fn a_spoken_session_does_what_was_said() {
    use voice_core::{
        Language,
        handsfree::{HandsFree, Reply},
        router::{AppCatalog, Command, Edit},
    };
    // separate requests, further apart than a command keeps it listening; a short pause within one
    let script = [
        "I'll send it.",
        "type the report is ready.",
        "send it.",
        "undo.",
        "Benji. [[slnc 1200]] select all.",
        "open Slack.",
        "Benji, I'm running a bit late, sorry. Send it.",
        "I told Benji about it.",
        "Benji, tell the team the build is green. [[slnc 900]] I'll ship it after lunch.",
    ]
    .join(" [[slnc 9000]] ");
    let samples = spoken("Samantha", &script);

    let models = Models::new(ROOT);
    let mut listener = Listener::new(&models, None).expect("a listener");
    let transcriber = Transcriber::parakeet(&models, Parakeet::V2English).expect("parakeet");
    let mut hands_free = HandsFree::new("Benji", Language::ALL.to_vec(), vec![]).expect("a wake word");
    hands_free.toggle();
    let apps = AppCatalog::new(["Slack".to_string()]);
    let hints = ["Benji".to_string()];

    let mut heard: Vec<Heard> = samples.chunks(1_600).flat_map(|c| listener.push(c)).collect();
    heard.extend(listener.finish());
    let mut replies = Vec::new();
    for h in heard {
        if let Heard::Sentence { start, samples } = h {
            let end = start + samples.len() as u64;
            let text = transcriber.read(&samples, &hints);
            replies.extend(hands_free.heard(&text, start / 16, end / 16, &apps));
        }
    }
    let reply = |text: &str, then| Reply { text: text.into(), then };
    let expected = [
        reply("the report is ready.", None),
        reply("", Some(Command::Send)),
        reply("", Some(Command::Edit(Edit::SelectAll))),
        reply("", Some(Command::Open("Slack".into()))),
        // the model hears this one as "late. Sorry, send it."
        reply("I'm running a bit late. Sorry.", Some(Command::Send)),
        reply("tell the team the build is green.", None),
        reply(" I'll ship it after lunch.", None),
    ];
    assert_eq!(replies, expected);
}

/// Two people taking turns on a call: each sentence goes to the voice that said it, as the meeting notes do.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs models/"]
fn two_voices_taking_turns_are_told_apart() {
    use voice_core::voices::{SAME_PERSON, Voices};
    let turns = [
        ("Daniel", "Thanks for joining. Let's go through the launch plan for Friday."),
        ("Karen", "Sounds good. I finished the pricing page yesterday afternoon."),
        ("Daniel", "Great. Did the designs for the checkout page get signed off?"),
        ("Karen", "Not yet, I'm waiting on two comments from the marketing team."),
        ("Daniel", "Okay, let's follow up with them before the end of the day."),
    ];
    let quiet = vec![0.0; 16_000];
    let samples: Vec<f32> =
        turns.iter().flat_map(|(voice, text)| [spoken(voice, text), quiet.clone()]).flatten().collect();

    let models = Models::new(ROOT);
    let mut listener = Listener::new(&models, None).expect("a listener");
    let prints = voice_speech::Voiceprints::new(&models).expect("the speaker model");
    let mut heard: Vec<Heard> = samples.chunks(1_600).flat_map(|c| listener.push(c)).collect();
    heard.extend(listener.finish());
    let mut voices = Voices::default();
    let who: Vec<usize> = heard
        .iter()
        .filter_map(|h| match h {
            Heard::Sentence { samples, .. } => prints.of(samples),
            Heard::WakeWord { .. } => None,
        })
        .map(|print| voices.add(&print, SAME_PERSON))
        .collect();
    assert_eq!(who, [0, 1, 0, 1, 0]);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs models/ and the indic-bn model"]
fn bangla_is_read_in_bangla() {
    let transcriber = Transcriber::bangla(&Models::new(ROOT)).expect("bangla model");
    let said = "আমি আজকে অফিসে যাব না";
    let heard = transcriber.read(&spoken("Piya", said), &["Frigade".to_string()]);
    // it heard "আমি আজকে অফিস এ যাবো না": the case ending split off, and যাব spelled the spoken way
    for word in ["আমি", "আজকে", "অফিস", "না"] {
        assert!(heard.split_whitespace().any(|w| w == word), "{word} in {heard:?}");
    }
    assert!(heard.chars().all(|c| c == ' ' || ('\u{0980}'..='\u{09FF}').contains(&c)), "{heard:?}");
    assert_eq!(transcriber.read(&vec![0.0; 16_000], &[]), "", "silence");
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs models/ and the indic-bn model"]
fn bangla_commands_are_done() {
    use voice_core::{
        Language,
        router::{AppCatalog, Command, Edit, dictation},
    };
    let transcriber = Transcriber::bangla(&Models::new(ROOT)).expect("bangla model");
    let apps = AppCatalog::default();
    let heard = |said: &str| dictation(&transcriber.read(&spoken("Piya", said), &[]), &[Language::Bangla], &apps);
    assert_eq!(heard("পাঠাও।"), (String::new(), Some(Command::Send)));
    assert_eq!(heard("নতুন লাইন।"), (String::new(), Some(Command::Edit(Edit::NewLine))));
    assert_eq!(heard("লেখো আমি আসছি।"), ("আমি আসছি".to_string(), None));
    // not checked: with this voice "সেন্ড ইট" at the end came out as "সেনদ", and "স্ল্যাক খোলো" as "শ হলো"
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs models/"]
fn a_listener_keeps_going_after_a_pause() {
    // the wake word's listener lets go of a half-heard sentence when a dictation takes the microphone, then goes on
    let mut listener = Listener::new(&Models::new(ROOT), None).expect("silence filter");
    let sentence = spoken("Samantha", "This is the first one.");
    let half = &sentence[..sentence.len() / 2];
    assert!(listener.push(half).is_empty());
    let dropped = listener.finish();
    assert_eq!(dropped.len(), 1, "the half-heard one, let go");
    let mut later = listener.push(&spoken("Samantha", "And this one comes after the dictation."));
    later.extend(listener.push(&vec![0.0; 16_000]));
    assert_eq!(later.len(), 1, "heard as before");
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs models/"]
fn a_meeting_is_regrouped_into_its_voices_afterwards() {
    use voice_speech::regroup::{Spoken, cluster_voices, fold_small};
    // three voices, four lines each, taking turns
    let voices = ["Daniel", "Karen", "Samantha"];
    let lines = [
        "Thanks for joining, let's go through the launch plan for Friday.",
        "I finished the pricing page yesterday afternoon and sent it round.",
        "The designs for the checkout page still need two more comments.",
        "Let's follow up with the marketing team before the end of the day.",
    ];
    let prints = voice_speech::Voiceprints::new(&Models::new(ROOT)).expect("the speaker model");
    let (mut all, mut truth, mut lengths) = (Vec::new(), Vec::new(), Vec::new());
    for line in lines {
        for (v, voice) in voices.iter().enumerate() {
            let samples = spoken(voice, line);
            lengths.push(samples.len() as u64 / 16);
            all.push(prints.of(&samples).expect("a voiceprint"));
            truth.push(v);
        }
    }
    let (count, labels) = cluster_voices(&all, None);
    let spoken: Vec<Spoken> =
        labels.iter().zip(&lengths).zip(&all).map(|((&voice, &ms), print)| Spoken { voice, ms, print }).collect();
    let (folded, after) = fold_small(&spoken);
    assert_eq!((count, after), (3, 3), "{labels:?}");
    assert!((0..12).all(|i| (0..12).all(|j| (truth[i] == truth[j]) == (folded[i] == folded[j]))), "{folded:?}");
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs models/ and the indic-hi model"]
fn hindi_is_read_in_hindi() {
    let transcriber = Transcriber::hindi(&Models::new(ROOT)).expect("hindi model");
    let said = "मैं आज ऑफिस नहीं जाऊँगा। क्या तुम कल आओगे?";
    let heard = transcriber.read(&spoken("Lekha", said), &["Frigade".to_string()]);
    // it heard "मैं आज ऑफिस नहीं जाऊँगा क्या तुम कल आओगे", though मैं and जाऊँगा sometimes lose their dots
    for word in ["आज", "ऑफिस", "नहीं", "तुम", "कल"] {
        assert!(heard.split_whitespace().any(|w| w == word), "{word} in {heard:?}");
    }
    assert!(heard.chars().all(|c| c == ' ' || ('\u{0900}'..='\u{097F}').contains(&c)), "{heard:?}");
    assert_eq!(transcriber.read(&vec![0.0; 16_000], &[]), "", "silence");
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs models/ and the indic-hi model"]
fn hindi_commands_are_done() {
    use voice_core::{
        Language,
        router::{Action, AppCatalog, Command, Edit, request},
    };
    let transcriber = Transcriber::hindi(&Models::new(ROOT)).expect("hindi model");
    let apps = AppCatalog::default();
    // as said after the wake word, where the computer's own commands count too
    let heard = |said: &str| request(&transcriber.read(&spoken("Lekha", said), &[]), &[Language::Hindi], &apps, true);
    assert_eq!(heard("भेज दो।"), (String::new(), Some(Command::Send)));
    assert_eq!(heard("नई लाइन।"), (String::new(), Some(Command::Edit(Edit::NewLine))));
    assert_eq!(heard("गाना रोको।"), (String::new(), Some(Command::Do(Action::PlayPause))));
    assert_eq!(heard("स्क्रीन लॉक करो।"), (String::new(), Some(Command::Do(Action::LockScreen))));
    let (text, then) = heard("लिखो कल मिलते हैं।");
    assert!(then.is_none() && text.starts_with("कल मिलते"), "{text:?}");
    // a whole message with भेज दो at its end is text: it is sent only with सेंड इट
    assert_eq!(heard("उसे पैसे भेज दो"), ("उसे पैसे भेज दो".to_string(), None));
    // not checked: with this voice "सेंड इट" came out as "स इट", and टैब and म्यूट were misheard too
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs models/ and whisper tiny"]
fn english_and_bangla_are_told_apart() {
    let spotter = Spotter::new(&Models::new(ROOT)).expect("whisper tiny");
    let pick = |voice: &str, said: &str| spotter.pick(&spoken(voice, said), &["en", "bn"]).expect("a pick");
    let (language, sure) = pick("Rishi", "Can you move the button a little to the left and make it smaller?");
    assert_eq!(language, "en");
    assert!(sure > 0.9, "{sure}");
    let (language, sure) = pick("Samantha", "Let's send the report to the whole team before lunch tomorrow.");
    assert_eq!(language, "en");
    assert!(sure > 0.9, "{sure}");
    let (language, sure) = pick("Piya", "আমি কাল সকালে অফিসে যাব, তারপর মিটিংটা শেষ করে বাড়ি ফিরব।");
    assert_eq!(language, "bn");
    assert!(sure > 0.9, "{sure}");
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs models/"]
fn a_sentence_so_far_is_there_while_it_is_said() {
    // what the Meetings window shows in grey before a sentence ends
    let mut listener = Listener::new(&Models::new(ROOT), None).expect("silence filter");
    assert!(listener.so_far(usize::MAX).is_none(), "nobody talking");
    let sentence = spoken("Samantha", "Can you check the server, because the users are complaining about it.");
    let most = &sentence[..sentence.len() * 3 / 4];
    assert!(listener.push(most).is_empty());
    let so_far = listener.so_far(usize::MAX).expect("still talking");
    assert!(so_far.len() > most.len() / 2 && so_far.len() <= most.len(), "{} of {}", so_far.len(), most.len());
    assert_eq!(listener.so_far(16_000).map(|s| s.len()), Some(16_000), "only the last second");
    let mut rest = listener.push(&sentence[most.len()..]);
    rest.extend(listener.push(&vec![0.0; 16_000]));
    assert_eq!(rest.len(), 1, "the sentence, ended");
    assert!(listener.so_far(usize::MAX).is_none(), "nobody talking again");
}
