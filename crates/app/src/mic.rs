// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The microphone, as 16 kHz mono: the one chosen, or the Mac's default.

use cpal::{
    FromSample, Sample, SampleFormat, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::sync::{
    atomic::{AtomicBool, AtomicU8, Ordering},
    mpsc::{Receiver, Sender, channel},
};
use voice_core::{onboarding::Permission, session::Problem};
use voice_speech::Resampler;

/// Listens until dropped.
pub struct Mic {
    microphone: Microphone,
    _stream: cpal::Stream,
    samples: Receiver<Vec<f32>>,
    resampler: Resampler,
}

/// How a microphone is connected, where that matters to the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    BuiltIn,
    Bluetooth,
    Phone,
    Other,
}

/// A microphone plugged in now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Microphone {
    /// As macOS and the settings file call it.
    pub name: String,
    pub kind: Kind,
}

impl Microphone {
    fn of(device: &cpal::Device) -> Option<Self> {
        let kind = device.id().ok().map_or(Kind::Other, |id| system::kind(id.id()));
        Some(Self { name: device_name(device)?, kind })
    }

    /// Its name as the pill shows it.
    pub fn label(&self) -> &str {
        if self.kind == Kind::BuiltIn { "Built-in microphone" } else { &self.name }
    }

    /// What to know before choosing it.
    pub fn note(&self) -> Option<&'static str> {
        match self.kind {
            Kind::BuiltIn if system::lid_closed() => Some("Off while the laptop is closed"),
            Kind::BuiltIn => Some("Recommended"),
            Kind::Bluetooth => Some("Bluetooth, so words may be missed"),
            Kind::Phone => Some("Your phone"),
            Kind::Other => None,
        }
    }
}

impl Mic {
    pub fn open() -> Result<Self, Problem> {
        // a blocked microphone still opens, and hears nothing
        if permission() == Permission::Blocked {
            return Err(Problem::MicrophoneBlocked);
        }
        // the one chosen in Settings, while it's plugged in
        let chosen = crate::settings::load().microphone;
        let host = cpal::default_host();
        let named =
            // the name was saved trimmed: one that ends in a space is still the one chosen
            chosen.and_then(|name| {
                host.input_devices().ok()?.find(|d| device_name(d).is_some_and(|it| it.trim() == name.trim()))
            });
        let device = named.or_else(|| host.default_input_device()).ok_or(Problem::MicrophoneDevice)?;
        let microphone = Microphone::of(&device).ok_or(Problem::MicrophoneDevice)?;
        // both open too, and hear nothing
        if microphone.kind == Kind::BuiltIn && system::lid_closed() {
            return Err(Problem::LidClosed);
        }
        if device.id().is_ok_and(|id| system::taken(id.id())) {
            return Err(Problem::MicrophoneTaken);
        }
        let config = device.default_input_config().map_err(|_| Problem::MicrophoneDevice)?;
        let resampler = Resampler::new(config.sample_rate()).ok_or(Problem::MicrophoneDevice)?;
        let (send, samples) = channel();
        let stream = match config.sample_format() {
            SampleFormat::F32 => listen::<f32>(&device, &config, send),
            SampleFormat::I16 => listen::<i16>(&device, &config, send),
            SampleFormat::I32 => listen::<i32>(&device, &config, send),
            _ => return Err(Problem::MicrophoneDevice),
        }
        .map_err(|_| Problem::MicrophoneDevice)?;
        stream.play().map_err(|_| Problem::MicrophoneDevice)?;
        Ok(Self { microphone, _stream: stream, samples, resampler })
    }

    /// The one that was opened, which isn't the one chosen while that's unplugged.
    pub fn microphone(&self) -> &Microphone {
        &self.microphone
    }

    /// What came in since the last call.
    pub fn take(&mut self) -> Vec<f32> {
        let new: Vec<f32> = self.samples.try_iter().flatten().collect();
        // one that isn't allowed is silent, exactly
        if !HEARD.load(Ordering::Relaxed) && new.iter().any(|sample| *sample != 0.) {
            HEARD.store(true, Ordering::Relaxed);
        }
        if new.is_empty() { new } else { self.resampler.push(&new) }
    }
}

/// The microphones plugged in now, the Mac's own first.
pub fn all() -> Vec<Microphone> {
    let devices = cpal::default_host().input_devices();
    let mut all: Vec<Microphone> = devices.into_iter().flatten().filter_map(|d| Microphone::of(&d)).collect();
    all.sort_by_key(|microphone| microphone.kind != Kind::BuiltIn);
    all.dedup();
    all
}

/// The one the Mac would use by itself.
pub fn the_default() -> Option<Microphone> {
    Microphone::of(&cpal::default_host().default_input_device()?)
}

fn device_name(device: &cpal::Device) -> Option<String> {
    Some(device.description().ok()?.name().to_string())
}

fn listen<T>(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    send: Sender<Vec<f32>>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels()).max(1);
    device.build_input_stream(
        config.config(),
        move |data: &[T], _: &_| {
            let mono =
                data.chunks(channels).map(|f| f.iter().map(|s| f32::from_sample(*s)).sum::<f32>() / f.len() as f32);
            let _ = send.send(mono.collect());
        },
        |error| eprintln!("microphone: {error}"),
        None,
    )
}

/// What they answered to macOS's question in this run of the app: 0 not yet, or one of these.
static ANSWER: AtomicU8 = AtomicU8::new(0);
const YES: u8 = 1;
const NO: u8 = 2;
/// Something was heard, which nothing is without permission.
static HEARD: AtomicBool = AtomicBool::new(false);

/// Whether the app may use the microphone.
pub fn permission() -> Permission {
    judged(system::permission(), ANSWER.load(Ordering::Relaxed), HEARD.load(Ordering::Relaxed))
}

/// Has macOS ask about the microphone, if it hasn't yet: [`permission`] says the answer once there is one.
pub fn ask() {
    system::ask(|yes| ANSWER.store(if yes { YES } else { NO }, Ordering::Relaxed));
}

/// macOS goes on telling a running app "not asked" when the question came from a microphone being opened, so what was
/// answered or heard here counts more than that.
fn judged(told: Permission, answer: u8, heard: bool) -> Permission {
    match told {
        Permission::NotAsked if heard || answer == YES => Permission::Allowed,
        Permission::NotAsked if answer == NO => Permission::Blocked,
        told => told,
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::Kind;
    use block2::RcBlock;
    use core_foundation::{
        base::{CFType, CFTypeRef, TCFType},
        boolean::CFBoolean,
        string::{CFString, CFStringRef},
    };
    use objc2::{class, msg_send, runtime::Bool};
    use objc2_foundation::NSString;
    use std::{ffi::c_void, ptr};
    use voice_core::onboarding::Permission;

    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }

    const fn code(name: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*name)
    }

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyData(
            object: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
            data: *mut c_void,
        ) -> i32;
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOServiceMatching(name: *const std::ffi::c_char) -> *mut c_void;
        fn IOServiceGetMatchingService(port: u32, matching: *mut c_void) -> u32;
        fn IORegistryEntryCreateCFProperty(
            entry: u32,
            key: CFStringRef,
            allocator: *const c_void,
            options: u32,
        ) -> CFTypeRef;
        fn IOObjectRelease(object: u32) -> i32;
    }

    /// A 4-byte property of an audio object.
    fn property(object: u32, selector: u32, qualifier: Option<&CFString>) -> Option<u32> {
        let address = Address { selector, scope: code(b"glob"), element: 0 };
        let text = qualifier.map(CFString::as_concrete_TypeRef);
        let (qualifier_size, qualifier) = match &text {
            Some(text) => (size_of::<CFStringRef>() as u32, ptr::from_ref(text).cast()),
            None => (0, ptr::null()),
        };
        let (mut value, mut size) = (0u32, 4u32);
        // SAFETY: a documented call with an address, an optional CFString and room for the 4 bytes these properties are
        let status = unsafe {
            AudioObjectGetPropertyData(object, &address, qualifier_size, qualifier, &mut size, (&raw mut value).cast())
        };
        (status == 0 && size == 4).then_some(value)
    }

    /// The device with this unique id.
    fn device(uid: &str) -> Option<u32> {
        property(1, code(b"uidd"), Some(&CFString::new(uid))).filter(|device| *device != 0)
    }

    pub fn kind(uid: &str) -> Kind {
        match device(uid).and_then(|device| property(device, code(b"tran"), None)).map(u32::to_be_bytes).as_ref() {
            Some(b"bltn") => Kind::BuiltIn,
            Some(b"blue" | b"blea") => Kind::Bluetooth,
            Some(b"ccwd" | b"ccwl") => Kind::Phone,
            _ => Kind::Other,
        }
    }

    /// Whether another app keeps this device to itself ("hog mode"). Sharing it, as calls do, is fine.
    pub fn taken(uid: &str) -> bool {
        let owner = device(uid).and_then(|device| property(device, code(b"oink"), None)).map(u32::cast_signed);
        owner.is_some_and(|owner| owner != -1 && owner.cast_unsigned() != std::process::id())
    }

    /// False on a Mac with no lid.
    pub fn lid_closed() -> bool {
        // SAFETY: the matching dictionary is used up by the lookup, and the entry is let go after its one use
        let state = unsafe {
            let entry = IOServiceGetMatchingService(0, IOServiceMatching(c"IOPMrootDomain".as_ptr()));
            if entry == 0 {
                return false;
            }
            let key = CFString::new("AppleClamshellState");
            let state = IORegistryEntryCreateCFProperty(entry, key.as_concrete_TypeRef(), ptr::null(), 0);
            IOObjectRelease(entry);
            state
        };
        // SAFETY: not null, and ours to release
        let state = (!state.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(state) });
        state.and_then(|state| state.downcast::<CFBoolean>()).is_some_and(bool::from)
    }

    #[link(name = "AVFoundation", kind = "framework")]
    unsafe extern "C" {
        static AVMediaTypeAudio: &'static NSString;
    }

    /// Asks the first time, and answers at once when it was asked before. On a thread of its own.
    pub fn ask(answered: impl Fn(bool) + 'static) {
        let answered = RcBlock::new(move |yes: Bool| answered(yes.as_bool()));
        // SAFETY: a class method taking a media type and a block that takes a BOOL, which it copies
        unsafe {
            msg_send![class!(AVCaptureDevice), requestAccessForMediaType: AVMediaTypeAudio, completionHandler: &*answered]
        }
    }

    pub fn permission() -> Permission {
        // SAFETY: a class method taking a media type and returning AVAuthorizationStatus, an NSInteger
        let status: isize =
            unsafe { msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio] };
        match status {
            0 => Permission::NotAsked,
            // restricted, denied
            1 | 2 => Permission::Blocked,
            _ => Permission::Allowed,
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::Kind;
    use voice_core::onboarding::Permission;

    // TODO(windows): how a microphone is connected
    pub fn kind(_uid: &str) -> Kind {
        Kind::Other
    }

    pub fn taken(_uid: &str) -> bool {
        false
    }

    pub fn lid_closed() -> bool {
        false
    }

    pub fn ask(answered: impl Fn(bool) + 'static) {
        answered(true);
    }

    // TODO(windows): the privacy setting for microphones
    pub fn permission() -> Permission {
        Permission::Allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_counts_though_macos_still_says_not_asked() {
        use Permission::*;
        assert_eq!(judged(NotAsked, 0, false), NotAsked);
        assert_eq!(judged(NotAsked, YES, false), Allowed);
        assert_eq!(judged(NotAsked, NO, false), Blocked);
        assert_eq!(judged(NotAsked, 0, true), Allowed, "a dictation was heard");
        assert_eq!(judged(Blocked, YES, true), Blocked, "turned off since");
        assert_eq!(judged(Allowed, NO, false), Allowed, "turned on since");
    }

    /// Says what this computer has: `cargo test -p voice-app microphones_here -- --ignored --nocapture`.
    #[test]
    #[ignore = "depends on what's plugged in"]
    fn microphones_here() {
        let started = std::time::Instant::now();
        for microphone in all() {
            println!("{microphone:?}: {:?}, {:?}", microphone.label(), microphone.note());
        }
        for device in cpal::default_host().input_devices().into_iter().flatten() {
            let taken = device.id().is_ok_and(|id| system::taken(id.id()));
            println!("{:?} kept by another app: {taken}", device_name(&device));
        }
        println!("lid closed: {}, in {:?}", system::lid_closed(), started.elapsed());
        let again = std::time::Instant::now();
        all();
        println!("all again in {:?}", again.elapsed());
    }
}
