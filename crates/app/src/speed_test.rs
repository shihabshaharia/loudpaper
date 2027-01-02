// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! `loudpaper --speed-test`: how fast the English models read on this computer, written to a file to show. The sentence
//! they read is said by the computer's own voice, so nobody's words are in it, and nothing is sent anywhere.

use std::{fmt::Write, fs, time::Instant};
use voice_speech::{Models, Parakeet, Transcriber};

#[cfg(windows)]
const SENTENCE: &str = "Please send the second draft to the whole team before lunch tomorrow, and tell them that we \
                        moved the meeting to Thursday afternoon because two people are away.";
/// Each reads this many times after the first, and the middle one counts.
const AGAIN: usize = 5;

pub fn run(models: &Models, recording: Option<String>) {
    let mut said = String::new();
    let mut note = |line: String| {
        println!("{line}");
        let _ = writeln!(said, "{line}");
    };
    note(format!("Loudpaper {} speed test", env!("CARGO_PKG_VERSION")));
    for line in system::about() {
        note(line);
    }
    note(format!("threads Loudpaper chooses: {}", voice_speech::threads()));
    let Some(samples) = recording.or_else(system::say).and_then(|path| voice_speech::read_wav(&path)) else {
        note("no recording to read: this computer has no voice to say one with".into());
        return finish(&said);
    };
    note(format!("the recording: {:.1} s of speech", samples.len() as f32 / voice_speech::SAMPLE_RATE as f32));
    note(String::new());
    note("model                                 load    first read    later reads".into());
    let mut try_one = |name: &str, load: &dyn Fn() -> Result<Transcriber, voice_speech::Error>| {
        let began = Instant::now();
        let model = match load() {
            Ok(model) => model,
            Err(error) => return note(format!("{name:<36}  {error}")),
        };
        let loaded = began.elapsed().as_secs_f32();
        let timed = || {
            let began = Instant::now();
            let words = model.read(&samples, &[]).split_whitespace().count();
            (began.elapsed().as_secs_f32(), words)
        };
        let (first, words) = timed();
        let mut later: Vec<f32> = (0..AGAIN).map(|_| timed().0).collect();
        later.sort_by(f32::total_cmp);
        note(format!("{name:<36}  {loaded:>4.2} s  {first:>8.2} s  {:>9.2} s   {words} words", later[AGAIN / 2]));
    };
    for (name, full) in [("as Windows runs it", false), ("at full speed", true)] {
        if full {
            full_speed();
        }
        try_one(&format!("Cohere, {name}"), &|| Transcriber::cohere(models));
        try_one(&format!("Parakeet as before, {name}"), &|| {
            Transcriber::parakeet_with(models, Parakeet::V2English, 4, true)
        });
    }
    for threads in [1, 2, 4, 8] {
        try_one(&format!("Cohere, {threads} threads"), &|| Transcriber::cohere_with(models, threads));
    }
    for threads in [2, 4, 8] {
        try_one(&format!("Parakeet, {threads} threads"), &|| {
            Transcriber::parakeet_with(models, Parakeet::V2English, threads, true)
        });
    }
    try_one("Parakeet, quicker search, 4 threads", &|| {
        Transcriber::parakeet_with(models, Parakeet::V2English, 4, false)
    });
    // not their language, but as long a recording: they write less of it, so these are only about as slow as the real thing
    try_one("Bangla", &|| Transcriber::bangla(models));
    try_one("Hindi", &|| Transcriber::hindi(models));
    finish(&said);
}

/// Keeps what was found, and shows it.
fn finish(said: &str) {
    let Some(file) = crate::settings::beside("Speed test.txt") else { return };
    if let Some(folder) = file.parent() {
        let _ = fs::create_dir_all(folder);
    }
    if let Err(error) = fs::write(&file, said.replace('\n', "\r\n")) {
        return eprintln!("speed test: {error}");
    }
    println!("kept in {}", file.display());
    if cfg!(windows) && std::env::var_os("CI").is_none() {
        let _ = std::process::Command::new(r"C:\Windows\System32\notepad.exe").arg(file).spawn();
    }
}

/// Asks Windows not to run this process slowly. It does that, to save power, to ones with no window in front, which is
/// what the speech helper always is, while the person waits for their words.
pub fn full_speed() {
    system::full_speed();
}

#[cfg(windows)]
mod system {
    use super::SENTENCE;
    use std::path::PathBuf;
    use windows::Win32::System::{
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::{
            GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetProcessInformation,
        },
    };

    #[repr(C)]
    #[derive(Default)]
    struct Power {
        plugged_in: u8,
        flag: u8,
        percent: u8,
        saver: u8,
        seconds: [u32; 2],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemPowerStatus(status: *mut Power) -> i32;
    }

    pub fn about() -> Vec<String> {
        let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let mut power = Power::default();
        // SAFETY: both only fill in what they're given, which is the size they expect
        unsafe {
            let _ = GlobalMemoryStatusEx(&mut memory);
            GetSystemPowerStatus(&mut power);
        }
        let gigabytes = |bytes: u64| bytes as f64 / f64::from(1 << 30);
        let power = match (power.plugged_in, power.saver) {
            (0, 1) => "on battery, battery saver on",
            (0, _) => "on battery",
            (1, _) => "plugged in",
            _ => "not known",
        };
        vec![
            format!("processor: {}", std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default()),
            format!("runs at once: {}", std::thread::available_parallelism().map_or(0, usize::from)),
            format!("memory: {:.1} GB, {:.1} GB free", gigabytes(memory.ullTotalPhys), gigabytes(memory.ullAvailPhys)),
            format!("power: {power}"),
        ]
    }

    /// The sentence said by the computer's own voice, into a file.
    pub fn say() -> Option<String> {
        let file: PathBuf = std::env::temp_dir().join("loudpaper-speed-test.wav");
        let script = format!(
            "Add-Type -AssemblyName System.Speech; $v = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
             $f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, 'Sixteen', 'Mono'); \
             $v.SetOutputToWaveFile('{}', $f); $v.Speak('{SENTENCE}'); $v.Dispose()",
            file.to_str()?.replace('\'', "''")
        );
        let said = crate::helper(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .status();
        said.ok()?.success().then(|| file.to_str().map(String::from))?
    }

    pub fn full_speed() {
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        // SAFETY: the structure this kind of information takes, and its size
        let set = unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                (&raw const state).cast(),
                size_of_val(&state) as u32,
            )
        };
        if let Err(error) = set {
            eprintln!("speech: Windows may slow the helper: {error}");
        }
    }
}

#[cfg(not(windows))]
mod system {
    pub fn about() -> Vec<String> {
        Vec::new()
    }

    pub fn say() -> Option<String> {
        None
    }

    pub fn full_speed() {}
}
