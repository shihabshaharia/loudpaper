// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

//! The Mac's own sound, everything but this app's: what the other side of a call says. 16 kHz mono, like the
//! microphone.
//!
//! A Core Audio process tap (macOS 14.2 and later) inside a private device clocked by the speakers, so nothing shows
//! up in Sound settings and the app never joins the call. macOS asks once for "System Audio Recording".

// Ported from Yogurt, app/native/yogurt-audio/main.swift (SystemAudio). Copyright (c) 2026 Frigade, MIT
// (licenses/yogurt-MIT.txt).

pub use system::{SystemAudio, permission};

#[cfg(target_os = "macos")]
mod system {
    use core_foundation::{
        array::CFArray,
        base::{CFType, TCFType},
        boolean::CFBoolean,
        dictionary::{CFDictionary, CFDictionaryRef},
        string::{CFString, CFStringRef},
    };
    use objc2::{
        msg_send,
        rc::{Allocated, Retained},
        runtime::{AnyClass, AnyObject},
        sel,
    };
    use objc2_foundation::{NSArray, NSString};
    use std::{
        ffi::{CStr, c_void},
        ptr,
        sync::mpsc::{Receiver, Sender, channel},
    };
    use voice_speech::Resampler;

    type ObjectId = u32;
    type Status = i32;
    type IoProcId = *mut c_void;
    type IoProc = extern "C" fn(
        device: ObjectId,
        now: *const c_void,
        input: *const BufferList,
        input_time: *const c_void,
        output: *mut BufferList,
        output_time: *const c_void,
        client: *mut c_void,
    ) -> Status;

    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct StreamFormat {
        sample_rate: f64,
        format_id: u32,
        format_flags: u32,
        bytes_per_packet: u32,
        frames_per_packet: u32,
        bytes_per_frame: u32,
        channels_per_frame: u32,
        bits_per_channel: u32,
        reserved: u32,
    }

    #[repr(C)]
    struct Buffer {
        channels: u32,
        bytes: u32,
        data: *mut c_void,
    }

    /// As many buffers as `count` says, the first here.
    #[repr(C)]
    struct BufferList {
        count: u32,
        buffers: [Buffer; 1],
    }

    /// Apps that play music and films and never hold a call: what they play isn't the meeting. No browser is here, nor
    /// anything people talk in.
    const PLAYERS: [&str; 13] = [
        // this app too, as the list may take the place of the processes left out
        "app.loudpaper.mac",
        "com.apple.Music",
        "com.apple.TV",
        "com.apple.podcasts",
        "com.apple.QuickTimePlayerX",
        "com.apple.iBooksX",
        "com.spotify.client",
        "com.spotify.client.helper",
        "org.videolan.vlc",
        "com.colliderli.iina",
        "io.mpv",
        "com.tidal.desktop",
        "com.amazon.music",
    ];

    const fn code(name: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*name)
    }
    const SYSTEM: ObjectId = 1;
    const UNKNOWN: ObjectId = 0;
    const GLOBAL: u32 = code(b"glob");
    const DEFAULT_OUTPUT: u32 = code(b"dOut");
    const DEVICE_UID: u32 = code(b"uid ");
    const NOMINAL_RATE: u32 = code(b"nsrt");
    const TAP_FORMAT: u32 = code(b"tfmt");
    const PID_TO_PROCESS: u32 = code(b"id2p");
    const FLOAT: u32 = 1;
    const NOT_INTERLEAVED: u32 = 1 << 5;

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyData(
            object: ObjectId,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
            data: *mut c_void,
        ) -> Status;
        fn AudioHardwareCreateProcessTap(description: *mut AnyObject, tap: *mut ObjectId) -> Status;
        fn AudioHardwareDestroyProcessTap(tap: ObjectId) -> Status;
        fn AudioHardwareCreateAggregateDevice(description: CFDictionaryRef, device: *mut ObjectId) -> Status;
        fn AudioHardwareDestroyAggregateDevice(device: ObjectId) -> Status;
        fn AudioDeviceCreateIOProcID(device: ObjectId, proc: IoProc, client: *mut c_void, id: *mut IoProcId) -> Status;
        fn AudioDeviceStart(device: ObjectId, id: IoProcId) -> Status;
        fn AudioDeviceStop(device: ObjectId, id: IoProcId) -> Status;
        fn AudioDeviceDestroyIOProcID(device: ObjectId, id: IoProcId) -> Status;
    }

    /// macOS's answer for "System Audio Recording": 0 allowed, 1 turned off, 2 not asked yet (or unknown). The same
    /// private call Yogurt makes; there is no public one.
    pub fn permission() -> i64 {
        type Preflight = unsafe extern "C" fn(CFStringRef, *const c_void) -> i64;
        // SAFETY: TCC.framework is on every Mac; the symbol is looked up, and used only if it's there
        unsafe {
            let tcc = libc_dlopen(c"/System/Library/PrivateFrameworks/TCC.framework/Versions/A/TCC".as_ptr(), 2);
            if tcc.is_null() {
                return 2;
            }
            let symbol = libc_dlsym(tcc, c"TCCAccessPreflight".as_ptr());
            if symbol.is_null() {
                return 2;
            }
            let preflight: Preflight = std::mem::transmute(symbol);
            preflight(CFString::new("kTCCServiceAudioCapture").as_concrete_TypeRef(), ptr::null())
        }
    }

    unsafe extern "C" {
        #[link_name = "dlopen"]
        fn libc_dlopen(path: *const std::ffi::c_char, mode: i32) -> *mut c_void;
        #[link_name = "dlsym"]
        fn libc_dlsym(handle: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
    }

    fn address(selector: u32) -> Address {
        Address { selector, scope: GLOBAL, element: 0 }
    }

    /// A fixed-size property.
    fn get<T: Default>(object: ObjectId, selector: u32, qualifier: Option<&[u8]>) -> Option<T> {
        let mut value = T::default();
        let mut size = size_of::<T>() as u32;
        let (q_size, q) = qualifier.map_or((0, ptr::null()), |q| (q.len() as u32, q.as_ptr().cast()));
        // SAFETY: the property's size is T's, and the qualifier lives for the call
        let status = unsafe {
            AudioObjectGetPropertyData(object, &address(selector), q_size, q, &mut size, (&raw mut value).cast())
        };
        (status == 0).then_some(value)
    }

    /// What the callback needs: where to send the sound, and how it's laid out.
    struct Tapped {
        send: Sender<Vec<f32>>,
        channels: u32,
    }

    extern "C" fn heard(
        _: ObjectId,
        _: *const c_void,
        input: *const BufferList,
        _: *const c_void,
        _: *mut BufferList,
        _: *const c_void,
        client: *mut c_void,
    ) -> Status {
        // SAFETY: `client` is the Tapped that lives until the device has stopped; `input` is Core Audio's for this call
        let (tapped, list) = unsafe { (&*client.cast::<Tapped>(), &*input) };
        // SAFETY: the list holds `count` buffers, laid out one after another
        let buffers = unsafe { std::slice::from_raw_parts(list.buffers.as_ptr(), list.count as usize) };
        // the tap's stream comes after any inputs the output device has
        let Some(buffer) = buffers.iter().rev().find(|b| b.channels == tapped.channels && !b.data.is_null()) else {
            return 0;
        };
        // SAFETY: float samples, as the format said; copied before returning, as the memory is reused
        let samples = unsafe { std::slice::from_raw_parts(buffer.data.cast::<f32>(), buffer.bytes as usize / 4) };
        let channels = tapped.channels.max(1) as usize;
        let mono = samples.chunks(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32).collect();
        let _ = tapped.send.send(mono);
        0
    }

    /// Records until dropped.
    pub struct SystemAudio {
        tap: ObjectId,
        device: ObjectId,
        proc: IoProcId,
        tapped: *mut Tapped,
        samples: Receiver<Vec<f32>>,
        resampler: Resampler,
    }

    impl SystemAudio {
        /// The first time, macOS asks the person and this waits for the answer: never call it on the app's own thread.
        pub fn start() -> Result<Self, String> {
            if permission() == 1 {
                return Err("System Audio Recording is turned off for Loudpaper in System Settings".into());
            }
            let class = AnyClass::get(c"CATapDescription").ok_or("needs macOS 14.2 or later")?;
            let (send, samples) = channel();
            let mut audio = Self {
                tap: UNKNOWN,
                device: UNKNOWN,
                proc: ptr::null_mut(),
                tapped: ptr::null_mut(),
                samples,
                resampler: Resampler::new(16_000).ok_or("resampler")?,
            };
            // SAFETY: Foundation and Core Audio's own classes, called as documented
            let (description, uuid) = unsafe {
                let me = get::<ObjectId>(SYSTEM, PID_TO_PROCESS, Some(&std::process::id().to_ne_bytes()));
                let left_out: Retained<AnyObject> = match me.filter(|&m| m != UNKNOWN) {
                    Some(me) => {
                        let me: Retained<AnyObject> =
                            msg_send![AnyClass::get(c"NSNumber").ok_or("NSNumber")?, numberWithUnsignedInt: me];
                        msg_send![AnyClass::get(c"NSArray").ok_or("NSArray")?, arrayWithObject: &*me]
                    }
                    None => msg_send![AnyClass::get(c"NSArray").ok_or("NSArray")?, array],
                };
                let description: Allocated<AnyObject> = msg_send![class, alloc];
                let description: Retained<AnyObject> =
                    msg_send![description, initStereoGlobalTapButExcludeProcesses: &*left_out];
                let uuid: Retained<AnyObject> = msg_send![AnyClass::get(c"NSUUID").ok_or("NSUUID")?, UUID];
                let bundle_ids = sel!(setBundleIDs:);
                // from macOS 26: by name, so one opened during the call is left out too
                if class.instance_method(bundle_ids).is_some() {
                    let players: Vec<_> = PLAYERS.iter().map(|id| NSString::from_str(id)).collect();
                    let players = NSArray::from_retained_slice(&players);
                    let () = msg_send![&*description, setBundleIDs: &*players];
                }
                let () = msg_send![&*description, setUUID: &*uuid];
                let () = msg_send![&*description, setPrivate: true];
                // 0: the sound still plays as usual
                let () = msg_send![&*description, setMuteBehavior: 0isize];
                let text: Retained<AnyObject> = msg_send![&*uuid, UUIDString];
                let utf8: *const std::ffi::c_char = msg_send![&*text, UTF8String];
                (description, CStr::from_ptr(utf8).to_string_lossy().into_owned())
            };
            // SAFETY: a tap description, and somewhere to put the tap
            let status =
                unsafe { AudioHardwareCreateProcessTap(Retained::as_ptr(&description).cast_mut(), &mut audio.tap) };
            if status != 0 {
                audio.tap = UNKNOWN;
                return Err(format!("the tap failed ({status}): is System Audio Recording allowed?"));
            }
            let mut format = get::<StreamFormat>(audio.tap, TAP_FORMAT, None).ok_or("the tap's format")?;
            if format.format_flags & FLOAT == 0
                || (format.format_flags & NOT_INTERLEAVED != 0 && format.channels_per_frame > 1)
            {
                return Err(format!("the tap's format isn't interleaved floats: {:#x}", format.format_flags));
            }

            // a private device around the tap, clocked by the speakers. With only the tap in it, it never runs.
            let output = get::<ObjectId>(SYSTEM, DEFAULT_OUTPUT, None).filter(|&d| d != UNKNOWN).ok_or("no output")?;
            let output_uid = get::<CFStringRef>(output, DEVICE_UID, None).filter(|s| !s.is_null()).ok_or("no uid")?;
            // SAFETY: a Get of a CFString property hands over a reference
            let output_uid = unsafe { CFString::wrap_under_create_rule(output_uid) };
            let pair = |key: &str, value: CFType| (CFString::new(key).as_CFType(), value);
            let sub_device = CFDictionary::from_CFType_pairs(&[pair("uid", output_uid.as_CFType())]);
            let sub_tap = CFDictionary::from_CFType_pairs(&[
                pair("uid", CFString::new(&uuid).as_CFType()),
                pair("drift", CFBoolean::true_value().as_CFType()),
            ]);
            let device_uid = format!("loudpaper-{uuid}");
            let description = CFDictionary::from_CFType_pairs(&[
                pair("name", CFString::new("Loudpaper").as_CFType()),
                pair("uid", CFString::new(&device_uid).as_CFType()),
                pair("master", output_uid.as_CFType()),
                pair("subdevices", CFArray::from_CFTypes(&[sub_device]).as_CFType()),
                pair("private", CFBoolean::true_value().as_CFType()),
                pair("stacked", CFBoolean::false_value().as_CFType()),
                pair("tapautostart", CFBoolean::false_value().as_CFType()),
                pair("taps", CFArray::from_CFTypes(&[sub_tap]).as_CFType()),
            ]);
            // SAFETY: a dictionary of the documented keys, and somewhere to put the device
            let status =
                unsafe { AudioHardwareCreateAggregateDevice(description.as_concrete_TypeRef(), &mut audio.device) };
            if status != 0 {
                audio.device = UNKNOWN;
                return Err(format!("the private device failed ({status})"));
            }
            // a Bluetooth headset in call mode runs at 16 kHz while the tap may still say 48
            if let Some(rate) = get::<f64>(audio.device, NOMINAL_RATE, None).filter(|&r| r > 0.) {
                format.sample_rate = rate;
            }
            audio.resampler = Resampler::new(format.sample_rate as u32).ok_or("the tap's sample rate")?;
            audio.tapped = Box::into_raw(Box::new(Tapped { send, channels: format.channels_per_frame }));
            // SAFETY: the callback and its data outlive the device: both go in drop, after it stops
            let status =
                unsafe { AudioDeviceCreateIOProcID(audio.device, heard, audio.tapped.cast(), &mut audio.proc) };
            if status != 0 {
                return Err(format!("listening failed ({status})"));
            }
            // SAFETY: the device and its callback, just made
            let status = unsafe { AudioDeviceStart(audio.device, audio.proc) };
            if status != 0 {
                return Err(format!("starting failed ({status})"));
            }
            Ok(audio)
        }

        /// What came in since the last call.
        pub fn take(&mut self) -> Vec<f32> {
            let new: Vec<f32> = self.samples.try_iter().flatten().collect();
            if new.is_empty() { new } else { self.resampler.push(&new) }
        }
    }

    // SAFETY: the pointers are its own, made in start and freed in drop; the callback only touches a Sender
    unsafe impl Send for SystemAudio {}

    impl Drop for SystemAudio {
        fn drop(&mut self) {
            // SAFETY: each was made by start, and is undone once, in the reverse order
            unsafe {
                if self.device != UNKNOWN {
                    if !self.proc.is_null() {
                        AudioDeviceStop(self.device, self.proc);
                        AudioDeviceDestroyIOProcID(self.device, self.proc);
                    }
                    AudioHardwareDestroyAggregateDevice(self.device);
                }
                if self.tap != UNKNOWN {
                    AudioHardwareDestroyProcessTap(self.tap);
                }
                if !self.tapped.is_null() {
                    drop(Box::from_raw(self.tapped));
                }
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    // TODO(windows): WASAPI loopback, as Yogurt's yogurt-audio-win does
    pub struct SystemAudio;

    impl SystemAudio {
        pub fn start() -> Result<Self, String> {
            Err("not on this system yet".into())
        }

        pub fn take(&mut self) -> Vec<f32> {
            Vec::new()
        }
    }

    pub fn permission() -> i64 {
        2
    }
}
