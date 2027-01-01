# Third-party notices

This app is licensed under the GNU AGPL v3 (see [LICENSE](LICENSE)). It includes code from other projects, which
keeps its own notice.

## Yogurt

Parts of `crates/core` are ported from TypeScript to Rust from
[FrigadeHQ/yogurt](https://github.com/FrigadeHQ/yogurt), commit `d2683aadef4936f2fadcc58efa400b38fbeeecb5`.
Copyright (c) 2026 Frigade, MIT licensed: [licenses/yogurt-MIT.txt](licenses/yogurt-MIT.txt).

| Here | Yogurt source |
| --- | --- |
| `crates/core/src/clean.rs` | `app/src/shared/cleanRead.ts` |
| `crates/core/src/words.rs` | `app/src/main/dictation/words.ts` |
| `crates/core/src/session.rs` | `app/src/main/dictation/session.ts` |
| `crates/core/src/transcript.rs` | `app/src/shared/transcript.ts` |
| `crates/core/src/echo.rs` | `app/src/main/asr/echo.ts`, tests from `app/test/echo.test.ts` |
| `crates/core/src/echo_detect.rs` | `app/src/main/asr/echoDetect.ts`, tests from `app/test/echoDetect.test.ts` |
| `crates/speech/src/regroup.rs` | `app/src/main/voices/cluster.ts` and `floor.ts`, tests from `app/test/voices.test.ts` |
| `crates/notes/src/summary.rs` | `app/src/main/notes/enhance.ts`, tests from `app/test/enhance.test.ts` |
| `crates/notes/src/chat.rs` | `app/src/main/chat.ts`, tests from `app/test/chat.test.ts` |
| `crates/notes/src/library/*.rs` | `app/src/main/library/{chunks,filters,kind,retrieve,prompt}.ts`, `askAbout.ts`, `shared/citations.ts`, tests from `app/test/library*.test.ts`, `askAbout.test.ts` |
| `crates/notes/src/engine.rs` | `app/src/engine/sampling.ts`, `control.ts`, tests from `app/test/sampling.test.ts` |
| `crates/app/src/system_audio.rs` | `app/native/yogurt-audio/main.swift` (SystemAudio) |
| `crates/app/src/meeting.rs` | the two tracks of `app/src/main/capture.ts` and `meeting.ts` |
| `crates/core/src/names.rs` | which line gets which name: `app/src/main/callNames/attribute.ts`, `app/src/main/voices/assign.ts` |
| `crates/app/src/call_names.rs` | asking Chromium for its page: `app/native/yogurt-mac/main.swift` |

Their tests are ported from `app/test/cleanRead.test.ts`, `app/test/dictation.test.ts` and
`app/test/transcriptView.test.ts`.

## Hex

How `crates/core/src/names.rs` finds the people's tiles and the talking mark in Google Meet and Slack follows
`src/meeting/speakers/meet.rs` and `slack.rs` of [anomalyco/hex](https://github.com/anomalyco/hex), commit
`2bf034f55949a34fa89797bdc426e202c4948dcd`. Copyright (c) 2026 Christopher Langton, MIT licensed:
[licenses/hex-MIT.txt](licenses/hex-MIT.txt).

## Libraries

GPUI (Zed Industries) and sherpa-onnx are Apache 2.0; nalgebra, for regrouping voices, is Apache 2.0. regex and serde_json (meeting notes) are MIT or Apache 2.0. Summaries and Ask run llama-server (llama.cpp and ggml, MIT), which is inside the app with the OpenSSL (Apache 2.0) and LLVM OpenMP (Apache 2.0 with LLVM's exceptions) libraries it uses; their licences are in the app's `Resources/llama-licences`. Every crate's licence text is in
[licenses/THIRD-PARTY-CRATES.md](licenses/THIRD-PARTY-CRATES.md), made from `Cargo.lock` by `scripts/crate-licenses.py`
(run it again when dependencies change) and copied into the app; it covers both programs, Loudpaper and loudpaper-mcp.
42 crates, mostly the objc2 family, name their licence but ship no text; the file gives the standard text of each
licence they name with their copyright holders. accesskit's source points to a Chromium licence file its
packages don't ship; the text is copied from its repository. sherpa-onnx's native libraries aren't
Rust crates: what's in them, with their licences, is in [licenses/NATIVE-LIBRARIES.md](licenses/NATIVE-LIBRARIES.md).

## Fonts

Both come inside the app, from [google/fonts](https://github.com/google/fonts), under the SIL Open Font License 1.1.
Changed only in that each weight is a file of its own, made from the one file with all of them by
`fonttools varLib.instancer FONT.ttf wght=500 --update-name-table --static`.

- Hanken Grotesk, for everything but titles. Copyright 2021 The Hanken Grotesk Project Authors:
  [licenses/hanken-grotesk-OFL.txt](licenses/hanken-grotesk-OFL.txt).
- Besley, for titles. Copyright 2020 The Besley Project Authors:
  [licenses/besley-OFL.txt](licenses/besley-OFL.txt).

## Models

Models are downloaded by the app (or, for development, `scripts/fetch-models.sh`), never stored in this repo. Each keeps its own terms.

- Parakeet TDT 0.6B v2 by NVIDIA: CC BY 4.0. Credited in Settings > General > About.
- Gemma 4 E2B (instruction-tuned, QAT Q4_0) by Google, for meeting summaries and Ask: Apache 2.0. Fetched by `scripts/fetch-notes-model.sh`.
- Silero VAD: MIT.
- Bangla IndicConformer by AI4Bharat, for Bangla dictation: MIT (its model card). The ONNX export used is OpenVoiceOS's
  `ai4bharat-indicconformer-bn-onnx`, which states no licence of its own that I could find.
- Hindi IndicConformer by AI4Bharat, for Hindi dictation: MIT (its model card). The ONNX export used is OpenVoiceOS's
  `ai4bharat-indicconformer-hi-onnx`, which states no licence of its own either.
- Cohere Transcribe 2.0 Nano by Cohere, for English, as packed for transcribe.cpp (Q4_K_M) by Handy Computer: Apache
  2.0. Fetched by the app on Windows. It runs on transcribe.cpp (https://github.com/handy-computer/transcribe.cpp) and ggml:
  MIT. Their code is in this repo, in [vendor/transcribe-cpp-sys](vendor/transcribe-cpp-sys), with its
  [licence](vendor/transcribe-cpp-sys/LICENSE) and
  [what Loudpaper changed](vendor/transcribe-cpp-sys/LOUDPAPER.md).
- VoxLingua107 language identification (SpeechBrain's ECAPA-TDNN, trained on VoxLingua107), to tell Bangla from
  Hindi when several languages are chosen: Apache 2.0. The int8 ONNX export by krut42 (27 MB) is fetched by
  `scripts/fetch-language-models.sh voxlingua`. It runs on the ONNX Runtime that sherpa-onnx carries.
- Word frequency lists for English, Bangla and Hindi (crates/core/words/), the 30,000 most common words of each,
  made by `scripts/make-word-lists.py` from wordfreq by Robyn Speer (https://github.com/rspeer/wordfreq): data
  CC BY-SA 4.0, which may be used in a GPLv3/AGPLv3 work. Built from Wikipedia, subtitles, news, books, web text,
  Twitter and Reddit; see wordfreq's README for each source.
- Srota-Conv by moorlee (moorlee/srota-conv-qwen3-asr-0.6b-hinglish), a Hinglish fine-tune of Qwen3-ASR 0.6B by
  Alibaba's Qwen team, both Apache 2.0, to read Hindi dictations with English in them a second time for their
  English. The sherpa-onnx int8 export by scazzy (qwen3-asr-0.6b-hinglish-hiacc-v1-sherpa-onnx-int8, Apache 2.0,
  952 MB) is fetched by `scripts/fetch-language-models.sh hinglish`; without it, Hindi dictations are read as before.
- English pronunciations (crates/core/words/en-sounds.txt), the common words' entries from CMUdict by Carnegie Mellon
  University (https://github.com/cmusphinx/cmudict): BSD 2-Clause. Copyright (C) 1993-2015 Carnegie Mellon
  University. All rights reserved; the full licence is crates/core/words/en-sounds.LICENSE. Made by
  `scripts/make-english-sounds.py`, to find English words that the Hindi and Bangla models wrote in their own letters.
- Whisper tiny by OpenAI, to tell whether a dictation is English when several languages are chosen: MIT. The
  sherpa-onnx export (int8 files, 98 MB) is fetched by `scripts/fetch-language-models.sh tiny`.
- TitaNet small by NVIDIA, for telling voices apart in meeting notes. Its NGC page says it is covered by the NeMo
  Toolkit's licence (Apache 2.0). It was trained on VoxCeleb, Fisher and Switchboard; the last two are LDC data sets.
  **Not settled for a paid app:** check the terms before shipping it.
- sherpa-onnx keyword spotting model (GigaSpeech, 3.3M): only the wake word tester uses it now; the app reads the wake
  word from the speech model's text instead. Apache 2.0 on its model page, but trained on data with non-commercial
  access terms, so it must not ship with a paid app.
