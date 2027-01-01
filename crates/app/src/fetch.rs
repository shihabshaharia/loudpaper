// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The models, fetched from where their makers publish them the first time they're wanted: English at setup, each
//! other language when it's chosen, and the summary model if summaries are. Nothing is sent but the requests for the
//! files; no account or token is used.
//!
//! Every file is checked against the one Loudpaper was tested with before it's put in place, so a cut-off or changed
//! download is never loaded. A download stopped partway goes on from where it stopped next time.
//!
//! The computer's own `curl` does the downloading. Archives are unpacked here, as Windows 10's `tar` can't read
//! `.tar.bz2`.

use std::{
    cell::Cell,
    collections::VecDeque,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, ExitStatus, Stdio},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use voice_core::{lang::Language, settings::Settings};

pub const CURL: &str = if cfg!(windows) { r"C:\Windows\System32\curl.exe" } else { "/usr/bin/curl" };

/// The models that are fetched together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pack {
    /// Dictation, meetings and the wake word, in English: always wanted.
    English,
    /// Cohere's small English model, quicker on a laptop's processor than the one in [`Self::English`].
    QuickEnglish,
    Bangla,
    Hindi,
    /// Hindi dictations with English in them, read again for their English: with Hindi and English both chosen.
    Hinglish,
    /// The model that writes meeting summaries and answers questions about them.
    Summaries,
}

impl Pack {
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::QuickEnglish => "Quicker English",
            Self::Bangla => "Bangla",
            Self::Hindi => "Hindi",
            Self::Hinglish => "Hindi with English",
            Self::Summaries => "Summaries",
        }
    }

    /// About how much it downloads, in bytes.
    pub fn size(self) -> u64 {
        self.parts().iter().map(|part| part.size).sum()
    }

    fn parts(self) -> &'static [Part] {
        match self {
            Self::English => ENGLISH,
            Self::QuickEnglish => QUICK_ENGLISH,
            Self::Bangla => BANGLA,
            Self::Hindi => HINDI,
            Self::Hinglish => HINGLISH,
            Self::Summaries => SUMMARIES,
        }
    }

    /// The packs these languages need, English always first.
    pub fn for_languages(languages: &[Language]) -> Vec<Pack> {
        let mut packs = vec![Pack::English];
        if languages.contains(&Language::Bangla) {
            packs.push(Pack::Bangla);
        }
        if languages.contains(&Language::Hindi) {
            packs.push(Pack::Hindi);
            if languages.contains(&Language::English) {
                packs.push(Pack::Hinglish);
            }
        }
        packs
    }

    /// How much more it is to fetch with `language` spoken beside the others in `languages`, in bytes.
    pub fn adds(language: Language, languages: &[Language]) -> u64 {
        let others: Vec<Language> = languages.iter().copied().filter(|l| *l != language).collect();
        let with: Vec<Language> = others.iter().copied().chain([language]).collect();
        let size = |languages: &[Language]| Self::for_languages(languages).into_iter().map(Self::size).sum::<u64>();
        match language {
            // there whatever they speak
            Language::English => Self::English.size(),
            _ => size(&with) - size(&others),
        }
    }
}

/// Whether what's said in any of these languages can be read, so notes of a meeting would have words in them.
pub fn can_read_some(languages: &[Language]) -> bool {
    languages.iter().any(|language| can_read(&[*language]))
}

/// Whether what's said in these languages can be read. Hindi can before the model for the English in it is here.
pub fn can_read(languages: &[Language]) -> bool {
    Pack::for_languages(languages).into_iter().all(|pack| pack == Pack::Hinglish || here(pack))
}

/// Every pack, in the order they're fetched.
pub const ALL: [Pack; 6] =
    [Pack::English, Pack::QuickEnglish, Pack::Bangla, Pack::Hindi, Pack::Hinglish, Pack::Summaries];

/// The packs these settings want: their languages', and the summary model if they said yes to it and nobody else writes them, or
/// want dictations tidied on this Mac.
pub fn wanted(settings: &Settings) -> Vec<Pack> {
    let mut packs = Pack::for_languages(settings.languages());
    // not on a Mac yet: there it's only being tried
    if cfg!(windows) && settings.languages().contains(&Language::English) {
        packs.insert(1, Pack::QuickEnglish);
    }
    if settings.needs_model() {
        packs.push(Pack::Summaries);
    }
    packs
}

static FETCHER: OnceLock<Fetcher> = OnceLock::new();

/// The app's one fetcher, for the models in `root`.
pub fn start(root: PathBuf) -> &'static Fetcher {
    FETCHER.get_or_init(|| Fetcher::new(root))
}

/// The app's fetcher, once started.
pub fn fetcher() -> Option<&'static Fetcher> {
    FETCHER.get()
}

/// Whether `pack` is on this Mac, in the app's models folder.
pub fn here(pack: Pack) -> bool {
    fetcher().is_some_and(|fetcher| ready(fetcher.root(), pack))
}

/// Whether every file of `pack` is in `root`. Only that they're there: each was checked as it was put there.
pub fn ready(root: &Path, pack: Pack) -> bool {
    pack.parts().iter().flat_map(Part::files).all(|(path, _)| root.join(path).is_file())
}

/// One download.
#[derive(Clone, Copy)]
struct Part {
    url: &'static str,
    /// The download's own checksum, where it's published; each file in it is checked anyway.
    sha256: Option<&'static str>,
    /// About how big the download is, for showing how far it's got.
    size: u64,
    how: How,
}

#[derive(Clone, Copy)]
enum How {
    /// Saved as this file in the models folder, its checksum the download's.
    File(&'static str),
    /// A `.tar.bz2`: these files from it, by where they are in it and so where they go, with their checksums.
    Unpack(&'static [(&'static str, &'static str)]),
    /// AI4Bharat's IndicConformer as OpenVoiceOS publishes it, saved as this file, with the facts about it that
    /// sherpa-onnx needs added at its end (its vocabulary, the `tokens.txt` beside it, fetched first). Then checked as
    /// a whole against the second checksum.
    Indic(&'static str, &'static str),
}

impl Part {
    fn is_in(&self, root: &Path) -> bool {
        self.files().iter().all(|(path, _)| root.join(path).is_file())
    }

    /// Each file this puts in the models folder, with its checksum once there.
    fn files(&self) -> Vec<(&'static str, &'static str)> {
        match &self.how {
            How::File(path) => vec![(path, self.sha256.unwrap_or_default())],
            How::Unpack(files) => files.to_vec(),
            How::Indic(path, whole) => vec![(path, whole)],
        }
    }
}

/// Cohere Transcribe 2.0 Nano, packed for transcribe.cpp by Handy. From one commit, which can't change.
const QUICK_ENGLISH: &[Part] = &[Part {
    url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11/cohere-transcribe-2.0-nano-Q4_K_M.gguf",
    sha256: Some("96685bb54510d43e6cd7c729d02931a232466721cc4de3cec5d5d4f3438bcf81"),
    size: 334_728_224,
    how: How::File("cohere-transcribe-2.0-nano/cohere-transcribe-2.0-nano-Q4_K_M.gguf"),
}];

const ENGLISH: &[Part] = &[
    // the silence filter
    Part {
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx",
        sha256: Some("9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6"),
        size: 643_854,
        how: How::File("silero_vad.onnx"),
    },
    // telling voices apart in meetings: NVIDIA's TitaNet small
    Part {
        url: "https://huggingface.co/csukuangfj/speaker-embedding-models/resolve/7829dca2f727a909e19d85983779c16db91a8f98/nemo_en_titanet_small.onnx",
        sha256: Some("ad4a1802485d8b34c722d2a9d04249662f2ece5d28a7a039063ca22f515a789e"),
        size: 40_257_283,
        how: How::File("nemo_en_titanet_small.onnx"),
    },
    // the wake word
    Part {
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/kws-models/sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01.tar.bz2",
        sha256: None,
        size: 17_626_723,
        how: How::Unpack(&[
            (
                "sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01/bpe.model",
                "c8a2a0129c4ab8e463164c142f82d25649661b122c8cd0b7aab5c9e80b90ad24",
            ),
            (
                "sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01/tokens.txt",
                "fd2ded4050a55d2b1578870ba8697d02371980217806b7558bd0a5cc60f3ba53",
            ),
            (
                "sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01/encoder-epoch-12-avg-2-chunk-16-left-64.int8.onnx",
                "1e721676515bcd42a186979733981213c66c80db680e1cc582dfedf3be76e678",
            ),
            (
                "sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01/decoder-epoch-12-avg-2-chunk-16-left-64.int8.onnx",
                "e40ff43297abe815e8898494c17e71bba2152d9d40fa3eb803f75d0f7533329a",
            ),
            (
                "sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01/joiner-epoch-12-avg-2-chunk-16-left-64.int8.onnx",
                "eae9da0c7e1e6c6a3f4cc42d167899c388f6c6701b94cb96320e4f55df79624c",
            ),
        ]),
    },
    // English dictation and meetings: NVIDIA's Parakeet TDT 0.6B v2. From one commit, which can't change: the archive on
    // GitHub was replaced by another in December 2026
    Part {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/84b478d541cdbf0c296a7ab5f1e20a6f8f998114/encoder.int8.onnx",
        sha256: Some("92a10bd9c23936ea0566c29f963bc57c2a5df4261b6a8921c39abea66557ca8b"),
        size: 652_282_309,
        how: How::File("sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/encoder.int8.onnx"),
    },
    Part {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/84b478d541cdbf0c296a7ab5f1e20a6f8f998114/decoder.int8.onnx",
        sha256: Some("4d097bae3bac5c96018d5293ba39f1b657296102b142affda40378f38b020f41"),
        size: 7_257_753,
        how: How::File("sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/decoder.int8.onnx"),
    },
    Part {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/84b478d541cdbf0c296a7ab5f1e20a6f8f998114/joiner.int8.onnx",
        sha256: Some("77a29f3e5ac7d37074e0af465391b80f314015d5b97f0f90c6c7767f1d56f428"),
        size: 1_739_080,
        how: How::File("sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/joiner.int8.onnx"),
    },
    Part {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/84b478d541cdbf0c296a7ab5f1e20a6f8f998114/tokens.txt",
        sha256: Some("ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d"),
        size: 9_384,
        how: How::File("sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/tokens.txt"),
    },
    // the live text while dictating: Parakeet's 110M English model
    Part {
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8.tar.bz2",
        sha256: None,
        size: 108_035_095,
        how: How::Unpack(&[
            (
                "sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8/encoder.int8.onnx",
                "0f35509ddeb9b39002fb077d979a9fe74f06eb0bc4dd5c34f512f82e5111d657",
            ),
            (
                "sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8/decoder.int8.onnx",
                "f7c331c5504c2e593c76ed22b728e3f554af6c4a383dde862e719ced08b1da19",
            ),
            (
                "sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8/joiner.int8.onnx",
                "bf7dff69e9f2cdbe9943d70da358f38b361c115ba0105bae7e908e0d6ec782f6",
            ),
            (
                "sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8/tokens.txt",
                "450e56bd2f036fe5b6aa821865838cc5aa9d8b0106134ce9a9ba0664abe6cd10",
            ),
        ]),
    },
];

/// Telling the chosen languages apart, for Bangla or Hindi: VoxLingua107 and the small Whisper.
macro_rules! telling_apart {
    () => {
        [
            Part {
                url: "https://huggingface.co/krut42/voice-lid-ecapa-voxlingua107/resolve/f050aac33e6908a2da7a74f6dde9790b79b69673/lid-ecapa-voxlingua107.int8.onnx",
                sha256: Some("3f1504000353f1da5015ae0df0bdae8d1fd7064680e45a8c9cb02740d78c4fa9"),
                size: 26_602_386,
                how: How::File("voxlingua107-ecapa-krut42/lid-ecapa-voxlingua107.int8.onnx"),
            },
            Part {
                url: "https://huggingface.co/krut42/voice-lid-ecapa-voxlingua107/resolve/f050aac33e6908a2da7a74f6dde9790b79b69673/lid-labels.txt",
                sha256: Some("8be3791b6a1dfe2db769f32e93d6e7571a42662f3336a33ad837409745d5af04"),
                size: 432,
                how: How::File("voxlingua107-ecapa-krut42/lid-labels.txt"),
            },
            Part {
                url: "https://huggingface.co/krut42/voice-lid-ecapa-voxlingua107/resolve/f050aac33e6908a2da7a74f6dde9790b79b69673/LICENSE",
                sha256: Some("c71d239df91726fc519c6eb72d318ec65820627232b2f796219e87dcf35d0ab4"),
                size: 11_357,
                how: How::File("voxlingua107-ecapa-krut42/LICENSE"),
            },
            Part {
                url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-tiny/resolve/65176e2deb88badc814a94058666cadccc29b61c/tiny-encoder.int8.onnx",
                sha256: Some("d24fb083ae3b1041fc24e97971d60e280c9342201fbb67b0ab428a8b4a51a434"),
                size: 12_937_772,
                how: How::File("sherpa-onnx-whisper-tiny/tiny-encoder.int8.onnx"),
            },
            Part {
                url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-tiny/resolve/65176e2deb88badc814a94058666cadccc29b61c/tiny-decoder.int8.onnx",
                sha256: Some("d2fece8dd42771f1df975c6c0445770d0c292bf7547c2cae04a6c0cc57540925"),
                size: 89_855_401,
                how: How::File("sherpa-onnx-whisper-tiny/tiny-decoder.int8.onnx"),
            },
            Part {
                url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-tiny/resolve/65176e2deb88badc814a94058666cadccc29b61c/tiny-tokens.txt",
                sha256: Some("b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126"),
                size: 816_730,
                how: How::File("sherpa-onnx-whisper-tiny/tiny-tokens.txt"),
            },
        ]
    };
}

const TELLING_APART: [Part; 6] = telling_apart!();

const BANGLA: &[Part] = &[
    // AI4Bharat's Bangla IndicConformer (MIT), exported to ONNX by OpenVoiceOS
    Part {
        url: "https://huggingface.co/OpenVoiceOS/ai4bharat-indicconformer-bn-onnx/resolve/46053d8f1c1b1ed12eb1b34f3f7ccf8512fb08b1/vocab.txt",
        sha256: Some("0d9b40979a36302b1e673fe45d90c81bc3f0a82882988b32ae004b866e30290a"),
        size: 2_727,
        how: How::File("indic-conformer-bn-openvoiceos/tokens.txt"),
    },
    Part {
        url: "https://huggingface.co/OpenVoiceOS/ai4bharat-indicconformer-bn-onnx/resolve/46053d8f1c1b1ed12eb1b34f3f7ccf8512fb08b1/model.int8.onnx",
        sha256: Some("800f1dd216bc85ebd0ab9b18f35e83d34665b61f24db382683a68616922bf753"),
        size: 137_677_313,
        how: How::Indic(
            "indic-conformer-bn-openvoiceos/model.int8.onnx",
            "302a1ebbbf32acf7ab59f0f51cf5163452aafb56ad3e4dcba9a2d877d1c31dcb",
        ),
    },
    TELLING_APART[0],
    TELLING_APART[1],
    TELLING_APART[2],
    TELLING_APART[3],
    TELLING_APART[4],
    TELLING_APART[5],
];

const HINDI: &[Part] = &[
    // the same, for Hindi
    Part {
        url: "https://huggingface.co/OpenVoiceOS/ai4bharat-indicconformer-hi-onnx/resolve/8960b8611af5b8c375d442d52907360176410c8b/vocab.txt",
        sha256: Some("152e58dc9469feb8f74fb006245616ad7cd91b3f7a5ace72ec53f970db10c981"),
        size: 2_700,
        how: How::File("indic-conformer-hi-openvoiceos/tokens.txt"),
    },
    Part {
        url: "https://huggingface.co/OpenVoiceOS/ai4bharat-indicconformer-hi-onnx/resolve/8960b8611af5b8c375d442d52907360176410c8b/model.int8.onnx",
        sha256: Some("c2044177b6d44494fe40be755466845a4c7bd1b5a5d1f6a15b33b2b4ba6011cd"),
        size: 137_677_313,
        how: How::Indic(
            "indic-conformer-hi-openvoiceos/model.int8.onnx",
            "3d9c96b436edb33abdf70ca683876fa6e868dd1f4c1853e622f2440455350e82",
        ),
    },
    TELLING_APART[0],
    TELLING_APART[1],
    TELLING_APART[2],
    TELLING_APART[3],
    TELLING_APART[4],
    TELLING_APART[5],
];

/// Srota-Conv (Apache-2.0), a Hinglish fine-tune of Qwen3-ASR 0.6B, exported to sherpa-onnx by scazzy.
macro_rules! hinglish {
    ($($file:literal, $sha:literal, $size:literal;)*) => {
        &[$(Part {
            url: concat!(
                "https://huggingface.co/scazzy/qwen3-asr-0.6b-hinglish-hiacc-v1-sherpa-onnx-int8/resolve/",
                "0b06309bc9fa7aa29ff0e45beae5f401bfef8ff0/",
                $file
            ),
            sha256: Some($sha),
            size: $size,
            how: How::File(concat!("qwen3-asr-0.6b-hinglish-int8/", $file)),
        }),*]
    };
}

const HINGLISH: &[Part] = hinglish! {
    "conv_frontend.onnx", "4857c84b097cd37e180579c1fe75467e8a43d74ac8372b6ccc990f178fff0c41", 44_148_281;
    "encoder.int8.onnx", "e96d02f4ad5c7a472bf29fd80894f96f96127361ca743b5b179dc7a5e1fded99", 6_529_560;
    "encoder.int8.onnx.data", "876328991d89be00379720b522521bbb99240c9a5b0bd42b429eaff718f1aeaa", 175_982_080;
    "decoder.int8.onnx", "7c2837203c68715e206ed6ba7eb3b37f12eb5f1c563b4e7d5f6496ed938b6734", 4_131_642;
    "decoder.int8.onnx.data", "f1a713bcaf255f7eebd7746b35f726639a2d44f83faf9e58b43d422053079b80", 751_800_320;
    "LICENSE", "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30", 11_358;
    "tokenizer/config.json", "bb87b35c4e6a819686a531c39afe7cbce3b96beca395c02493dd2638a3c9f6af", 5_871;
    "tokenizer/merges.txt", "8831e4f1a044471340f7c0a83d7bd71306a5b867e95fd870f74d0c5308a904d5", 1_671_853;
    "tokenizer/tokenizer.json", "bd2a97b55c8f7f9c328c73ee9b9178771037e9f566dfca8e238a063d41cbac92", 11_429_377;
    "tokenizer/tokenizer_config.json", "7f335cbd3b6f1036808e23613c1c1919f8d5570c11cb55420e5094e036f45669", 12_517;
    "tokenizer/vocab.json", "ca10d7e9fb3ed18575dd1e277a2579c16d108e32f27439684afa0e10b1440910", 2_776_833;
};

/// Google's Gemma 4 E2B, instruction-tuned and quantized to 4 bits by Google (Apache-2.0).
const SUMMARIES: &[Part] = &[Part {
    url: "https://huggingface.co/google/gemma-4-E2B-it-qat-q4_0-gguf/resolve/675cff42a74c774d6cb76f76d8eacb49b48c9b93/gemma-4-E2B_q4_0-it.gguf",
    sha256: Some("fa401b55b07ee70a54c6dae3903c783a6e65064312529ea57175cb5f8dec6634"),
    size: 3_349_516_256,
    how: How::File("gemma-4-E2B_q4_0-it.gguf"),
}];

/// Where fetching has got to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The pack being fetched, with how many of its bytes are in and how many there are.
    pub fetching: Option<(Pack, u64, u64)>,
    /// Those waiting their turn.
    pub waiting: Vec<Pack>,
    /// Those that couldn't be fetched, and why, in a few words: each is only tried again when asked.
    pub failures: Vec<(Pack, String)>,
    /// The internet went away part way: it's tried again by itself until it's back.
    pub offline: bool,
}

impl Status {
    /// How far the pack being fetched has got, in a few words: "English, 42% of 830 MB".
    pub fn line(&self) -> Option<String> {
        let (pack, done, total) = self.fetching?;
        let share = (done * 100).checked_div(total).unwrap_or(0);
        Some(format!("{}, {share}% of {}", pack.name(), megabytes(total)))
    }

    /// Whether `pack` is being fetched or waits its turn.
    pub fn coming(&self, pack: Pack) -> bool {
        self.fetching.is_some_and(|(p, ..)| p == pack) || self.waiting.contains(&pack)
    }

    /// Why `pack` couldn't be fetched, if it couldn't.
    pub fn failed(&self, pack: Pack) -> Option<&str> {
        self.failures.iter().find(|(p, _)| *p == pack).map(|(_, why)| why.as_str())
    }
}

/// A size as it's said: "830 MB", "3.3 GB".
pub fn megabytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else {
        format!("{} MB", bytes.div_ceil(1_000_000))
    }
}

/// What a download that lost its connection says.
const OFFLINE: &str = "no internet";
/// How long until it's tried again.
const TRY_AGAIN: Duration = Duration::from_secs(10);

/// Whether curl ended this way as the internet isn't there, or went away: no such host, no connection, too slow, or
/// broken off. Anything else, such as a file that's gone, trying again wouldn't put right.
fn lost_connection(code: Option<i32>) -> bool {
    matches!(code, Some(5 | 6 | 7 | 16 | 18 | 28 | 35 | 52 | 55 | 56 | 92))
}

/// Fetches packs one at a time, on a thread of its own.
#[derive(Clone)]
pub struct Fetcher {
    root: PathBuf,
    shared: Arc<Mutex<Shared>>,
}

#[derive(Default)]
struct Shared {
    status: Status,
    queue: VecDeque<Pack>,
    running: bool,
}

impl Fetcher {
    pub fn new(root: PathBuf) -> Self {
        Self { root, shared: Arc::default() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Fetches `pack` unless it's here already, on its way, or failed: that's only tried [`Fetcher::again`].
    pub fn want(&self, pack: Pack) {
        self.fetch_unless(pack, false);
    }

    /// Lets go of those waiting that aren't in `wanted` any more. One being fetched is finished.
    pub fn only(&self, wanted: &[Pack]) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.queue.retain(|pack| wanted.contains(pack));
            shared.status.waiting = shared.queue.iter().copied().collect();
        }
    }

    /// As [`Fetcher::want`], trying again one that failed.
    pub fn again(&self, pack: Pack) {
        self.fetch_unless(pack, true);
    }

    fn fetch_unless(&self, pack: Pack, again: bool) {
        if ready(&self.root, pack) {
            return;
        }
        let Ok(mut shared) = self.shared.lock() else { return };
        if shared.queue.contains(&pack) || shared.status.fetching.is_some_and(|(p, ..)| p == pack) {
            return;
        }
        if shared.status.failures.iter().any(|(p, _)| *p == pack) {
            if !again {
                return;
            }
            shared.status.failures.retain(|(p, _)| *p != pack);
        }
        shared.queue.push_back(pack);
        shared.status.waiting = shared.queue.iter().copied().collect();
        if !shared.running {
            shared.running = true;
            let me = self.clone();
            let started = thread::Builder::new().name("fetch".into()).spawn(move || me.run());
            if started.is_err() {
                shared.running = false;
            }
        }
    }

    pub fn status(&self) -> Status {
        self.shared.lock().map(|shared| shared.status.clone()).unwrap_or_default()
    }

    fn run(&self) {
        loop {
            let pack = {
                let Ok(mut shared) = self.shared.lock() else { return };
                let Some(pack) = shared.queue.pop_front() else {
                    shared.running = false;
                    shared.status.fetching = None;
                    shared.status.offline = false;
                    return;
                };
                shared.status.waiting = shared.queue.iter().copied().collect();
                shared.status.fetching = Some((pack, 0, pack.size()));
                pack
            };
            if !self.status().offline {
                eprintln!("fetch: {} ({} MB)", pack.name(), pack.size() / 1_000_000);
            }
            let fetched = self.fetch(pack);
            let Ok(mut shared) = self.shared.lock() else { return };
            shared.status.fetching = None;
            match fetched {
                // first in line again, once there's been time for it to come back
                Err(why) if why == OFFLINE && !stopping() => {
                    if !std::mem::replace(&mut shared.status.offline, true) {
                        eprintln!("fetch: no internet; {} goes on once it's back", pack.name());
                    }
                    shared.queue.push_front(pack);
                    shared.status.waiting = shared.queue.iter().copied().collect();
                    drop(shared);
                    thread::sleep(TRY_AGAIN);
                }
                Ok(()) => eprintln!("fetch: {} is here", pack.name()),
                Err(why) => {
                    eprintln!("fetch: {} couldn't be fetched: {why}", pack.name());
                    shared.status.failures.retain(|(p, _)| *p != pack);
                    shared.status.failures.push((pack, why));
                }
            }
        }
    }

    fn fetch(&self, pack: Pack) -> Result<(), String> {
        let total = pack.size();
        enough_room(&self.root, still_to_come(&self.root, pack))?;
        let mut before = 0;
        for part in pack.parts() {
            if !part.is_in(&self.root) {
                let had = Cell::new(None);
                let progress = |got: u64| {
                    let first = had.get().unwrap_or(got);
                    had.set(Some(first));
                    if let Ok(mut shared) = self.shared.lock() {
                        // more has come in than was there
                        shared.status.offline &= got <= first;
                        shared.status.fetching = Some((pack, before + got.min(part.size), total));
                    }
                };
                fetch_part(&self.root, part, progress)?;
            }
            before += part.size;
        }
        Ok(())
    }
}

/// The bytes `pack` still takes: what's left to download, and what's unpacked from it.
fn still_to_come(root: &Path, pack: Pack) -> u64 {
    let left = |part: &Part| {
        let got = fs::metadata(download_file(root, part)).map_or(0, |m| m.len());
        let unpacked = if matches!(part.how, How::Unpack(_)) { part.size } else { 0 };
        part.size.saturating_sub(got) + unpacked
    };
    pack.parts().iter().filter(|part| !part.is_in(root)).map(left).sum()
}

/// Room for `size` (a download, and what's unpacked from it beside it), and 2 GB to spare for meetings.
fn enough_room(root: &Path, size: u64) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|error| format!("no folder for the models: {error}"))?;
    let free = crate::kept_audio::free_kb(root).map(|kb| kb * 1024);
    let wanted = size + 2_000_000_000;
    match free {
        Some(free) if free < wanted => {
            Err(format!("{} GB free, {} GB needed", free / 1_000_000_000, wanted.div_ceil(1_000_000_000)))
        }
        _ => Ok(()),
    }
}

/// The folder downloads wait in, inside the models folder so they're moved, not copied, into place.
fn waiting_room(root: &Path) -> PathBuf {
    root.join(".fetching")
}

/// Where a part's download waits: by where it goes, as Bangla's and Hindi's models have the same name.
fn download_file(root: &Path, part: &Part) -> PathBuf {
    let goes = part.files().first().map_or("download", |(path, _)| *path);
    waiting_room(root).join(format!("{}.part", goes.replace('/', "_")))
}

/// Fetches a part. One gone on with that came out wrong is fetched once more from its start: an app that ended without
/// warning may have left its download going, and two were writing the same file.
fn fetch_part(root: &Path, part: &Part, progress: impl Fn(u64)) -> Result<(), String> {
    let download = download_file(root, part);
    let went_on = download.is_file();
    let fetched = fetch_part_once(root, part, &progress);
    // a wrong one was removed; one that only stopped short is still there, to go on with
    if fetched.is_err() && went_on && !download.is_file() && !stopping() {
        eprintln!("fetch: a download gone on with came out wrong; fetching it from its start");
        return fetch_part_once(root, part, &progress);
    }
    fetched
}

fn fetch_part_once(root: &Path, part: &Part, progress: &impl Fn(u64)) -> Result<(), String> {
    let room = waiting_room(root);
    fs::create_dir_all(&room).map_err(|error| format!("no folder to download into: {error}"))?;
    let name = part.url.rsplit('/').next().unwrap_or("download");
    let download = download_file(root, part);
    // all of it may be in already, if the app closed while it was being checked
    let got = fs::metadata(&download).map_or(0, |m| m.len());
    // longer than it should be, there's nothing to go on from
    if got > part.size {
        let _ = fs::remove_file(&download);
    }
    if part.sha256.is_none() || got != part.size {
        download_to(part.url, &download, progress)?;
    }
    if let Some(sha) = part.sha256
        && sha256(&download)? != sha
    {
        let _ = fs::remove_file(&download);
        return Err(format!("{name} came out different from the one Loudpaper was tested with"));
    }
    match &part.how {
        How::File(path) => put(&download, &root.join(path)),
        How::Indic(path, whole) => {
            let tokens = root.join(path).with_file_name("tokens.txt");
            let vocabulary =
                fs::read_to_string(&tokens).map_err(|error| format!("no vocabulary for {path}: {error}"))?;
            fs::OpenOptions::new()
                .append(true)
                .open(&download)
                .and_then(|mut file| file.write_all(&indic_facts(vocabulary.lines().count())))
                .map_err(|error| format!("{path} couldn't be made ready: {error}"))?;
            if sha256(&download)? != *whole {
                let _ = fs::remove_file(&download);
                return Err(format!("{path} came out different from the one Loudpaper was tested with"));
            }
            put(&download, &root.join(path))
        }
        How::Unpack(files) => {
            let unpacked = room.join(format!("{name}.unpacked"));
            let _ = fs::remove_dir_all(&unpacked);
            fs::create_dir_all(&unpacked).map_err(|error| format!("no folder to unpack into: {error}"))?;
            let wanted: Vec<_> = files.iter().map(|(path, _)| *path).collect();
            if let Err(why) = unpack(&download, &wanted, &unpacked) {
                let _ = fs::remove_dir_all(&unpacked);
                let _ = fs::remove_file(&download);
                return Err(format!("{name} couldn't be unpacked: {why}"));
            }
            for (path, sha) in *files {
                let file = unpacked.join(path);
                if sha256(&file)? != *sha {
                    let _ = fs::remove_dir_all(&unpacked);
                    let _ = fs::remove_file(&download);
                    return Err(format!("{path} came out different from the one Loudpaper was tested with"));
                }
            }
            for (path, _) in *files {
                put(&unpacked.join(path), &root.join(path))?;
            }
            let _ = fs::remove_dir_all(&unpacked);
            let _ = fs::remove_file(&download);
            Ok(())
        }
    }
}

/// Takes the files named in `wanted` out of a `.tar.bz2` and puts them in `folder`, by where they are in it. Nothing else
/// in it is written anywhere. Ends at the last of them, and fails if one isn't there.
fn unpack(archive: &Path, wanted: &[&str], folder: &Path) -> Result<(), String> {
    let archive = fs::File::open(archive).map_err(|error| error.to_string())?;
    let mut archive = tar::Archive::new(bzip2::read::MultiBzDecoder::new(io::BufReader::new(archive)));
    let mut left = wanted.to_vec();
    for entry in archive.entries().map_err(|error| error.to_string())? {
        let mut entry = entry.map_err(|error| error.to_string())?;
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let name = name.strip_prefix("./").unwrap_or(&name);
        let Some(at) = left.iter().position(|path| *path == name && entry.header().entry_type().is_file()) else {
            continue;
        };
        let to = folder.join(left.swap_remove(at));
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        let written = fs::File::create(&to).and_then(|mut file| io::copy(&mut entry, &mut file));
        written.map_err(|error| error.to_string())?;
        if left.is_empty() {
            return Ok(());
        }
    }
    Err(format!("no {} in it", left.join(", ")))
}

/// The downloads going on, to end with the app: one left behind would go on writing its file beside the next app's.
static GOING: Mutex<Vec<Arc<Mutex<Child>>>> = Mutex::new(Vec::new());
static STOPPING: AtomicBool = AtomicBool::new(false);

fn stopping() -> bool {
    STOPPING.load(Ordering::Relaxed)
}

/// The app is closing: ends what's downloading, and starts no more. What's in stays, to go on from.
pub fn stop() {
    STOPPING.store(true, Ordering::Relaxed);
    let Ok(mut going) = GOING.lock() else { return };
    for child in going.drain(..) {
        if let Ok(mut child) = child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Waits for a download to end, calling `progress` with how many bytes are in.
fn wait_for(child: &Mutex<Child>, to: &Path, progress: impl Fn(u64)) -> Result<ExitStatus, String> {
    loop {
        progress(fs::metadata(to).map_or(0, |m| m.len()));
        let ended = child.lock().map_err(|_| "curl was lost")?.try_wait();
        match ended {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => thread::sleep(Duration::from_millis(250)),
            Err(error) => return Err(format!("curl: {error}")),
        }
    }
}

/// Downloads `url` into `to`, going on from what's there, calling `progress` with how many bytes are in.
fn download_to(url: &str, to: &Path, progress: impl Fn(u64)) -> Result<(), String> {
    let mut curl = crate::helper(CURL);
    curl.args(["--fail", "--location", "--silent", "--show-error", "--retry", "3", "--retry-delay", "2"])
        // a connection that's gone quiet ends, rather than holding up every pack behind it
        .args(["--connect-timeout", "30", "--speed-limit", "1000", "--speed-time", "60"])
        .args(["--continue-at", "-", "--output"])
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let child = {
        let mut going = GOING.lock().map_err(|_| "the downloads stopped")?;
        if stopping() {
            return Err("Loudpaper is closing".into());
        }
        let child = curl.spawn().map_err(|error| format!("curl didn't start: {error}"))?;
        let child = Arc::new(Mutex::new(child));
        going.push(child.clone());
        child
    };
    let ended = wait_for(&child, to, progress);
    if let Ok(mut going) = GOING.lock() {
        going.retain(|other| !Arc::ptr_eq(other, &child));
    }
    let status = ended?;
    if status.success() {
        return Ok(());
    }
    let said = child.lock().ok().and_then(|mut child| child.stderr.take()).map(|mut err| {
        let mut said = String::new();
        let _ = io::Read::read_to_string(&mut err, &mut said);
        said
    });
    // 33: the server won't go on from partway, so it starts again next time
    if status.code() == Some(33) {
        let _ = fs::remove_file(to);
    }
    if lost_connection(status.code()) {
        return Err(OFFLINE.into());
    }
    Err(said
        .map(|s| s.trim().replace("curl: ", ""))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "no connection".into()))
}

fn sha256(file: &Path) -> Result<String, String> {
    sum::of(file).map_err(|why| {
        format!(
            "{} couldn't be checked: {why}",
            file.file_name().map_or_else(String::new, |n| n.to_string_lossy().into())
        )
    })
}

#[cfg(not(windows))]
mod sum {
    use std::path::Path;

    pub fn of(file: &Path) -> Result<String, String> {
        let out = crate::helper("/usr/bin/shasum").args(["-a", "256"]).arg(file).output();
        let out = out.map_err(|error| format!("shasum didn't start: {error}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let sum = text.split_whitespace().next().filter(|_| out.status.success());
        sum.map(str::to_string).ok_or_else(|| String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Worked out in the app itself, by Windows: certutil couldn't from the Store's copy.
#[cfg(windows)]
mod sum {
    use std::{fs::File, io::Read, path::Path};
    use windows::Win32::Security::Cryptography::{
        BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
        BCryptHashData,
    };

    struct Hash(BCRYPT_HASH_HANDLE);

    impl Drop for Hash {
        fn drop(&mut self) {
            // SAFETY: made by BCryptCreateHash, and let go of only here
            let _ = unsafe { BCryptDestroyHash(self.0) };
        }
    }

    pub fn of(file: &Path) -> Result<String, String> {
        let mut file = File::open(file).map_err(|error| error.to_string())?;
        let mut handle = BCRYPT_HASH_HANDLE::default();
        // SAFETY: Windows keeps the memory it needs for it, and `handle` outlives the call
        let made = unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut handle, None, None, 0) };
        made.ok().map_err(|error| error.to_string())?;
        let hash = Hash(handle);
        let mut some = vec![0; 1 << 20];
        loop {
            let read = file.read(&mut some).map_err(|error| error.to_string())?;
            if read == 0 {
                break;
            }
            // SAFETY: the handle is good until `hash` goes
            unsafe { BCryptHashData(hash.0, &some[..read], 0) }.ok().map_err(|error| error.to_string())?;
        }
        let mut sum = [0; 32];
        // SAFETY: as above, and a SHA-256 is 32 bytes
        unsafe { BCryptFinishHash(hash.0, &mut sum, 0) }.ok().map_err(|error| error.to_string())?;
        Ok(sum.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

/// Moves `from` to `to`, making its folder.
fn put(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder).map_err(|error| format!("no folder for {}: {error}", to.display()))?;
    }
    fs::rename(from, to).map_err(|error| format!("{} couldn't be put in place: {error}", to.display()))
}

/// The facts sherpa-onnx reads from an IndicConformer, as ONNX writes them at a model's end: its `metadata_props`
/// (field 14), each a key and a value. Byte for byte what `onnx.save` added for `scripts/fetch-language-models.sh`.
fn indic_facts(vocabulary: usize) -> Vec<u8> {
    let vocabulary = vocabulary.to_string();
    let facts = [
        ("vocab_size", vocabulary.as_str()),
        ("subsampling_factor", "4"),
        ("normalize_type", "per_feature"),
        ("model_type", "EncDecCTCModelBPE"),
    ];
    let mut out = Vec::new();
    for (key, value) in facts {
        let mut fact = Vec::new();
        field(&mut fact, 1, key.as_bytes());
        field(&mut fact, 2, value.as_bytes());
        field(&mut out, 14, &fact);
    }
    out
}

/// A protobuf field of bytes: its number and kind, its length, then the bytes.
fn field(out: &mut Vec<u8>, number: u64, bytes: &[u8]) {
    varint(out, (number << 3) | 2);
    varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push((n as u8 & 0x7F) | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

#[cfg(test)]
mod tests {
    use super::*;
    use voice_core::settings::Tidy;

    #[test]
    fn the_facts_added_to_an_indic_model_are_the_ones_it_was_tested_with() {
        let facts = indic_facts(257);
        assert_eq!(facts.len(), 108);
        assert_eq!(&facts[..14], b"\x72\x11\x0a\x0avocab_size");
        // and on this Mac, the end of the models in models/
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
        for folder in ["indic-conformer-bn-openvoiceos", "indic-conformer-hi-openvoiceos"] {
            let Ok(model) = fs::read(root.join(folder).join("model.int8.onnx")) else { continue };
            let lines = fs::read_to_string(root.join(folder).join("tokens.txt")).unwrap().lines().count();
            assert!(model.ends_with(&indic_facts(lines)), "{folder}");
        }
    }

    #[test]
    fn the_summary_model_is_only_fetched_to_be_used() {
        let mut settings = Settings::default();
        settings.summaries = Some(true);
        assert!(wanted(&settings).contains(&Pack::Summaries));
        settings.by_gemini = true;
        assert!(!wanted(&settings).contains(&Pack::Summaries), "Gemini writes them");
        settings.by_gemini = false;
        settings.summaries_by = Some(voice_core::settings::OwnAi::Claude);
        assert!(!wanted(&settings).contains(&Pack::Summaries), "their Claude does");
        settings.tidy = Tidy::Gemini;
        assert!(!wanted(&settings).contains(&Pack::Summaries), "nor for tidying by Gemini");
        settings.tidy = Tidy::Mac;
        assert!(wanted(&settings).contains(&Pack::Summaries), "dictations are tidied on this Mac");
    }

    #[test]
    fn each_language_needs_english_and_hindi_with_english_its_mixed_model() {
        use Language::*;
        assert_eq!(Pack::for_languages(&[English]), [Pack::English]);
        assert_eq!(Pack::for_languages(&[English, Bangla]), [Pack::English, Pack::Bangla]);
        assert_eq!(Pack::for_languages(&[Hindi]), [Pack::English, Pack::Hindi]);
        assert_eq!(Pack::for_languages(&[English, Hindi]), [Pack::English, Pack::Hindi, Pack::Hinglish]);
    }

    #[test]
    fn the_models_built_here_are_every_file_each_pack_fetches() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
        if !root.is_dir() {
            return;
        }
        for pack in [Pack::English, Pack::Bangla, Pack::Hindi, Pack::Hinglish, Pack::Summaries] {
            assert!(ready(root, pack), "{}", pack.name());
        }
        // and each checksum is that file's
        for (path, sha) in
            ENGLISH.iter().chain(BANGLA).flat_map(Part::files).filter(|(path, _)| !path.contains("LICENSE"))
        {
            assert_eq!(sha256(&root.join(path)).unwrap(), sha, "{path}");
        }
    }

    /// The real thing, about 830 MB: `LOUDPAPER_FETCH_INTO=/empty/folder cargo test -p voice-app -- --ignored fetches`.
    #[test]
    #[ignore = "downloads the English models"]
    fn fetches_english_for_real() {
        let Some(root) = std::env::var_os("LOUDPAPER_FETCH_INTO").map(PathBuf::from) else { return };
        let fetcher = Fetcher::new(root.clone());
        fetcher.want(Pack::English);
        let started = std::time::Instant::now();
        let mut shown = 0;
        while !ready(&root, Pack::English) {
            let status = fetcher.status();
            if let Some((pack, why)) = status.failures.first() {
                panic!("{}: {why}", pack.name());
            }
            if started.elapsed().as_secs() >= shown {
                eprintln!("{:?} {}", started.elapsed(), status.line().unwrap_or_default());
                shown += 30;
            }
            thread::sleep(Duration::from_millis(500));
        }
        eprintln!("English in {:?}", started.elapsed());
        // nothing left waiting, and the models load and hear
        assert!(fs::read_dir(waiting_room(&root)).map_or(true, |mut room| room.next().is_none()));
        let models = voice_speech::Models::new(&root);
        let english = voice_speech::Transcriber::parakeet(&models, voice_speech::Parakeet::V2English).unwrap();
        let wav = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"))
            .join("sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/test_wavs/0.wav");
        if let Some(samples) = voice_speech::read_wav(wav.to_str().unwrap()) {
            eprintln!("heard: {}", english.read(&samples, &[]));
        }
        voice_speech::Listener::new(&models, Some("hey loudpaper")).unwrap();
        voice_speech::Transcriber::live(&models).unwrap();
        voice_speech::Voiceprints::new(&models).unwrap();
    }

    #[test]
    fn packs_that_failed_stay_failed_until_asked_again() {
        let fetcher = Fetcher::new(PathBuf::from("/nonexistent/loudpaper-models"));
        {
            let mut shared = fetcher.shared.lock().unwrap();
            shared.status.failures = vec![(Pack::English, "no connection".into()), (Pack::Summaries, "no room".into())];
        }
        fetcher.want(Pack::English);
        fetcher.want(Pack::Summaries);
        let status = fetcher.status();
        assert!(status.waiting.is_empty() && status.fetching.is_none(), "{status:?}");
        assert_eq!(status.failed(Pack::Summaries), Some("no room"));
        assert_eq!(status.failed(Pack::English), Some("no connection"));
    }

    /// What's published under a name can be replaced, and then nobody new can use Loudpaper: the big models come from one
    /// commit, and the archives still on GitHub are judged by the files in them alone.
    #[test]
    fn the_models_come_from_addresses_that_cant_change() {
        for part in ENGLISH.iter().chain(BANGLA).chain(HINDI).chain(HINGLISH).chain(SUMMARIES) {
            let commit = part.url.split("/resolve/").nth(1).and_then(|rest| rest.split('/').next());
            let pinned = commit.is_some_and(|c| c.len() == 40 && c.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(pinned || part.size < 110_000_000, "{}", part.url);
        }
    }

    #[test]
    fn what_a_language_adds_is_said_before_it_is_fetched() {
        use Language::{Bangla, English, Hindi};
        assert_eq!(Pack::adds(English, &[English]), Pack::English.size());
        assert_eq!(Pack::adds(Bangla, &[English]), Pack::Bangla.size());
        assert_eq!(Pack::adds(Hindi, &[Bangla]), Pack::Hindi.size());
        assert_eq!(
            Pack::adds(Hindi, &[English, Hindi]),
            Pack::Hindi.size() + Pack::Hinglish.size(),
            "with English too, the model for both at once comes as well"
        );
    }

    #[test]
    fn a_files_sum_is_the_one_everyone_else_gets() {
        let file = std::env::temp_dir().join(format!("loudpaper-sum-{}", std::process::id()));
        fs::write(&file, "abc").unwrap();
        assert_eq!(sha256(&file).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        fs::remove_file(&file).unwrap();
        assert!(sha256(&file).unwrap_err().contains("couldn't be checked: "));
    }

    /// A `.tar.bz2` with these files in it.
    fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut tar = tar::Builder::new(bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::best()));
        for (path, bytes) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            tar.append_data(&mut header, path, *bytes).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn only_the_files_wanted_come_out_of_an_archive() {
        let folder = std::env::temp_dir().join(format!("loudpaper-unpack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let big: Vec<u8> = (0..2_000_000_u32).flat_map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes()).collect();
        let packed = archive(&[("model/README.md", b"no"), ("model/big.onnx", &big), ("./model/tokens.txt", b"yes")]);
        let file = folder.join("model.tar.bz2");
        fs::write(&file, &packed).unwrap();
        let out = folder.join("out");
        assert_eq!(unpack(&file, &["model/tokens.txt", "model/big.onnx"], &out), Ok(()));
        assert!(fs::read(out.join("model/big.onnx")).unwrap() == big);
        assert_eq!(fs::read(out.join("model/tokens.txt")).unwrap(), b"yes");
        assert!(!out.join("model/README.md").exists());
        // one that isn't there, one cut short, and something else altogether
        assert!(unpack(&file, &["model/big.onnx", "model/gone"], &out).unwrap_err().contains("model/gone"));
        fs::write(&file, &packed[..packed.len() / 2]).unwrap();
        assert!(unpack(&file, &["model/tokens.txt"], &out).is_err());
        fs::write(&file, "<html>not found</html>").unwrap();
        assert!(unpack(&file, &["model/tokens.txt"], &out).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    /// The archives English really comes in, already downloaded into the folder `LOUDPAPER_ARCHIVES`.
    #[test]
    #[ignore = "needs the archives"]
    fn unpacks_the_real_archives() {
        let Some(from) = std::env::var_os("LOUDPAPER_ARCHIVES").map(PathBuf::from) else { return };
        let mut unpacked = 0;
        for part in ENGLISH {
            let How::Unpack(files) = part.how else { continue };
            let name = part.url.rsplit('/').next().unwrap();
            let out = from.join(format!("{name}.out"));
            let wanted: Vec<_> = files.iter().map(|(path, _)| *path).collect();
            let started = std::time::Instant::now();
            unpack(&from.join(name), &wanted, &out).unwrap();
            eprintln!("{name} in {:.1?}", started.elapsed());
            for (path, sha) in files {
                assert_eq!(sha256(&out.join(path)).unwrap(), *sha, "{path}");
            }
            fs::remove_dir_all(&out).unwrap();
            unpacked += 1;
        }
        assert_eq!(unpacked, 2);
    }

    #[test]
    fn a_pack_is_ready_only_with_all_its_files() {
        let root = std::env::temp_dir().join(format!("loudpaper-fetch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        assert!(!ready(&root, Pack::Summaries));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("gemma-4-E2B_q4_0-it.gguf"), "").unwrap();
        assert!(ready(&root, Pack::Summaries));
        assert!(!ready(&root, Pack::English));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_download_that_isnt_there_says_so_and_leaves_nothing_in_place() {
        let root = std::env::temp_dir().join(format!("loudpaper-fetch-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let part = Part {
            url: "file:///nonexistent/loudpaper-model.onnx",
            sha256: Some("0"),
            size: 1,
            how: How::File("loudpaper-model.onnx"),
        };
        assert!(fetch_part(&root, &part, |_| {}).is_err());
        assert!(!root.join("loudpaper-model.onnx").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_download_two_apps_wrote_at_once_is_fetched_again_from_its_start() {
        let root = std::env::temp_dir().join(format!("loudpaper-fetch-twice-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let source = root.join("published.onnx");
        fs::write(&source, "the model").unwrap();
        let url: &'static str = Box::leak(format!("file://{}", source.display()).into_boxed_str());
        let sha: &'static str = Box::leak(sha256(&source).unwrap().into_boxed_str());
        let part = Part { url, sha256: Some(sha), size: 9, how: How::File("models/m.onnx") };
        let waiting = download_file(&root, &part);
        fs::create_dir_all(waiting.parent().unwrap()).unwrap();
        // as long as it should be, and longer: both wrong
        for wrong in ["xxx model", "the mothe model"] {
            fs::write(&waiting, wrong).unwrap();
            fetch_part(&root, &part, |_| {}).unwrap();
            assert_eq!(fs::read_to_string(root.join("models/m.onnx")).unwrap(), "the model");
        }
        // all in already: only checked, not asked for again
        fs::write(&waiting, "the model").unwrap();
        fs::remove_file(&source).unwrap();
        fetch_part(&root, &part, |_| {}).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn room_is_only_wanted_for_what_is_still_to_come() {
        let root = std::env::temp_dir().join(format!("loudpaper-fetch-room-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        assert_eq!(still_to_come(&root, Pack::Summaries), Pack::Summaries.size());
        let all = still_to_come(&root, Pack::English);
        assert!(all > Pack::English.size(), "and room to unpack");
        let waiting = download_file(&root, &SUMMARIES[0]);
        fs::create_dir_all(waiting.parent().unwrap()).unwrap();
        fs::write(&waiting, [0; 1_000]).unwrap();
        assert_eq!(still_to_come(&root, Pack::Summaries), Pack::Summaries.size() - 1_000);
        // a part that's in place takes none
        for (path, _) in ENGLISH[0].files() {
            fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
            fs::write(root.join(path), "").unwrap();
        }
        assert_eq!(still_to_come(&root, Pack::English), all - ENGLISH[0].size);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_language_unticked_before_its_turn_isnt_fetched() {
        let fetcher = Fetcher::new(PathBuf::from("/nonexistent/loudpaper-models"));
        fetcher.shared.lock().unwrap().queue.extend([Pack::Hindi, Pack::Hinglish, Pack::Summaries]);
        fetcher.only(&[Pack::English, Pack::Summaries]);
        assert_eq!(fetcher.status().waiting, [Pack::Summaries]);
    }

    #[test]
    fn a_file_unlike_the_tested_one_isnt_put_in_place() {
        let root = std::env::temp_dir().join(format!("loudpaper-fetch-changed-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let source = root.join("published.onnx");
        fs::write(&source, "not the model").unwrap();
        let url: &'static str = Box::leak(format!("file://{}", source.display()).into_boxed_str());
        let part = Part { url, sha256: Some("0000"), size: 13, how: How::File("models/m.onnx") };
        let error = fetch_part(&root, &part, |_| {}).unwrap_err();
        assert!(error.contains("different"), "{error}");
        assert!(!root.join("models/m.onnx").exists());
        // the right checksum, and it is
        let sha: &'static str = Box::leak(sha256(&source).unwrap().into_boxed_str());
        let part = Part { url, sha256: Some(sha), size: 13, how: How::File("models/m.onnx") };
        fetch_part(&root, &part, |_| {}).unwrap();
        assert_eq!(fs::read_to_string(root.join("models/m.onnx")).unwrap(), "not the model");
        fs::remove_dir_all(&root).unwrap();
    }
}
