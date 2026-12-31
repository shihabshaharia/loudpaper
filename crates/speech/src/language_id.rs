// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Which of 107 languages a recording sounds like: SpeechBrain's ECAPA model trained on VoxLingua107 (Apache-2.0),
//! exported to ONNX by krut42. It tells Bangla from Hindi far better than Whisper does: 21 of 21 recordings here, against
//! Whisper tiny's 14. On English with a Bangla accent it can hear Bangla, so English is decided another way (see the
//! reader).
//!
//! sherpa-onnx has no way to run a model of our own, but it carries ONNX Runtime 1.28 inside it, so this calls that
//! runtime's C API directly: one runtime in the process, no second copy. The API is a table of functions; the slot
//! numbers below were read from that version's `onnxruntime_c_api.h` by a script, not counted by hand, and the table
//! only ever grows at the end, so they hold for later versions too.

use crate::{Error, Models};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    ptr::null_mut,
};

/// The runtime version the slots were read from; asking for it fails cleanly on an older runtime.
const API_VERSION: u32 = 28;
/// What the model hears: the first 10 s, as it was trained on.
const HEARS: usize = 10 * crate::SAMPLE_RATE as usize;

// slots in OrtApi, from onnxruntime_c_api.h v1.28.2
const GET_ERROR_MESSAGE: usize = 2;
const CREATE_ENV: usize = 3;
const CREATE_SESSION: usize = 7;
const RUN: usize = 9;
const CREATE_SESSION_OPTIONS: usize = 10;
const SET_INTRA_OP_NUM_THREADS: usize = 24;
const CREATE_TENSOR_WITH_DATA: usize = 49;
const GET_TENSOR_MUTABLE_DATA: usize = 51;
const CREATE_CPU_MEMORY_INFO: usize = 69;
const RELEASE_ENV: usize = 92;
const RELEASE_STATUS: usize = 93;
const RELEASE_MEMORY_INFO: usize = 94;
const RELEASE_SESSION: usize = 95;
const RELEASE_VALUE: usize = 96;
const RELEASE_SESSION_OPTIONS: usize = 100;

const LOGGING_WARNING: i32 = 2;
const ARENA_ALLOCATOR: i32 = 1;
const MEM_TYPE_DEFAULT: i32 = 0;
const ELEMENT_FLOAT: i32 = 1;

type Status = *mut c_void;

#[repr(C)]
struct ApiBase {
    get_api: unsafe extern "C" fn(version: u32) -> *const *const c_void,
    get_version_string: unsafe extern "C" fn() -> *const c_char,
}

unsafe extern "C" {
    /// In the ONNX Runtime sherpa-onnx links in.
    fn OrtGetApiBase() -> *const ApiBase;
}

/// The function in `slot`, as type `F`.
///
/// # Safety
/// `F` must be the slot's signature in the header.
unsafe fn slot<F: Copy>(api: *const *const c_void, slot: usize) -> F {
    // SAFETY: the table has more than `slot` entries (API_VERSION was granted), each a function pointer
    unsafe { std::mem::transmute_copy(&*api.add(slot)) }
}

pub struct LanguageId {
    api: *const *const c_void,
    env: *mut c_void,
    session: *mut c_void,
    memory: *mut c_void,
    labels: Vec<String>,
}

// SAFETY: a session may be run from any thread (ONNX Runtime's own promise); the rest is only read
unsafe impl Send for LanguageId {}

/// VoxLingua107's languages: its output holds one chance for each.
const LABELS: usize = 107;

impl LanguageId {
    pub fn new(models: &Models) -> Result<Self, Error> {
        let model = models.language_id("lid-ecapa-voxlingua107.int8.onnx")?;
        let labels = std::fs::read_to_string(models.language_id("lid-labels.txt")?)
            .map_err(|_| Error::ModelRejected("language"))?
            .split_whitespace()
            .map(String::from)
            .collect::<Vec<_>>();
        // the model gives exactly this many chances, and that many are read from its output
        if labels.len() != LABELS {
            return Err(Error::ModelRejected("language"));
        }
        let path = CString::new(model).map_err(|_| Error::ModelRejected("language"))?;
        // SAFETY: OrtGetApiBase is ONNX Runtime's entry point; each call below follows its header
        unsafe {
            let api = ((*OrtGetApiBase()).get_api)(API_VERSION);
            if api.is_null() {
                let version = CStr::from_ptr(((*OrtGetApiBase()).get_version_string)()).to_string_lossy();
                eprintln!("language: ONNX Runtime {version} is older than API {API_VERSION}");
                return Err(Error::ModelRejected("language"));
            }
            let mut me = Self { api, env: null_mut(), session: null_mut(), memory: null_mut(), labels };
            let create_env: unsafe extern "C" fn(i32, *const c_char, *mut *mut c_void) -> Status =
                slot(api, CREATE_ENV);
            let mut env = null_mut();
            me.check(create_env(LOGGING_WARNING, c"language".as_ptr(), &mut env))?;
            me.env = env;
            let create_options: unsafe extern "C" fn(*mut *mut c_void) -> Status = slot(api, CREATE_SESSION_OPTIONS);
            let mut options = null_mut();
            me.check(create_options(&mut options))?;
            let threads: unsafe extern "C" fn(*mut c_void, i32) -> Status = slot(api, SET_INTRA_OP_NUM_THREADS);
            let threaded = me.check(threads(options, 2));
            let create_session: unsafe extern "C" fn(
                *mut c_void,
                *const c_char,
                *mut c_void,
                *mut *mut c_void,
            ) -> Status = slot(api, CREATE_SESSION);
            let mut session = null_mut();
            let created =
                threaded.and_then(|()| me.check(create_session(me.env, path.as_ptr(), options, &mut session)));
            me.session = session;
            let release_options: unsafe extern "C" fn(*mut c_void) = slot(api, RELEASE_SESSION_OPTIONS);
            release_options(options);
            created?;
            let create_memory: unsafe extern "C" fn(i32, i32, *mut *mut c_void) -> Status =
                slot(api, CREATE_CPU_MEMORY_INFO);
            let mut memory = null_mut();
            me.check(create_memory(ARENA_ALLOCATOR, MEM_TYPE_DEFAULT, &mut memory))?;
            me.memory = memory;
            Ok(me)
        }
    }

    /// Each language's chance, likeliest first, by two-letter code ("bn", "hi", "en"). Empty if the model failed.
    pub fn chances(&self, samples: &[f32]) -> Vec<(String, f32)> {
        let mut heard = samples[..samples.len().min(HEARS)].to_vec();
        if heard.len() < crate::SAMPLE_RATE as usize / 4 {
            return Vec::new();
        }
        let logs = self.run(&mut heard).unwrap_or_default();
        let mut chances: Vec<(String, f32)> =
            self.labels.iter().zip(logs).map(|(code, log)| (code.clone(), log.exp())).collect();
        chances.sort_by(|a, b| b.1.total_cmp(&a.1));
        chances
    }

    fn run(&self, samples: &mut [f32]) -> Result<Vec<f32>, Error> {
        let shape = [1_i64, samples.len() as i64];
        // SAFETY: as in new; the tensor borrows `samples`, which outlives it, and is released before returning
        unsafe {
            let tensor: unsafe extern "C" fn(
                *const c_void,
                *mut c_void,
                usize,
                *const i64,
                usize,
                i32,
                *mut *mut c_void,
            ) -> Status = slot(self.api, CREATE_TENSOR_WITH_DATA);
            let mut input = null_mut();
            self.check(tensor(
                self.memory,
                samples.as_mut_ptr().cast(),
                size_of_val(samples),
                shape.as_ptr(),
                shape.len(),
                ELEMENT_FLOAT,
                &mut input,
            ))?;
            let run: unsafe extern "C" fn(
                *mut c_void,
                *const c_void,
                *const *const c_char,
                *const *const c_void,
                usize,
                *const *const c_char,
                usize,
                *mut *mut c_void,
            ) -> Status = slot(self.api, RUN);
            let (names, outputs) = ([c"wav".as_ptr()], [c"logp".as_ptr()]);
            let mut output = null_mut();
            let ran = self.check(run(
                self.session,
                std::ptr::null(),
                names.as_ptr(),
                [input.cast_const()].as_ptr(),
                1,
                outputs.as_ptr(),
                1,
                &mut output,
            ));
            let release: unsafe extern "C" fn(*mut c_void) = slot(self.api, RELEASE_VALUE);
            release(input);
            ran?;
            let data: unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> Status =
                slot(self.api, GET_TENSOR_MUTABLE_DATA);
            let mut at = null_mut();
            let read = self
                .check(data(output, &mut at))
                .map(|()| std::slice::from_raw_parts(at.cast::<f32>().cast_const(), self.labels.len()).to_vec());
            release(output);
            read
        }
    }

    /// Ok for no status; otherwise its message to stderr, and the status released.
    fn check(&self, status: Status) -> Result<(), Error> {
        if status.is_null() {
            return Ok(());
        }
        // SAFETY: a status the runtime returned, read then released once
        unsafe {
            let message: unsafe extern "C" fn(Status) -> *const c_char = slot(self.api, GET_ERROR_MESSAGE);
            eprintln!("language: {}", CStr::from_ptr(message(status)).to_string_lossy());
            let release: unsafe extern "C" fn(Status) = slot(self.api, RELEASE_STATUS);
            release(status);
        }
        Err(Error::ModelRejected("language"))
    }
}

impl Drop for LanguageId {
    fn drop(&mut self) {
        // SAFETY: each was made by the runtime, is released once, and nothing uses it after
        unsafe {
            for (thing, at) in
                [(self.memory, RELEASE_MEMORY_INFO), (self.session, RELEASE_SESSION), (self.env, RELEASE_ENV)]
            {
                if !thing.is_null() {
                    let release: unsafe extern "C" fn(*mut c_void) = slot(self.api, at);
                    release(thing);
                }
            }
        }
    }
}
