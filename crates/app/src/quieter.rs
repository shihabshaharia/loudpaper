// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Turns the computer's sound down while the person dictates, if they want that in Settings, and back: the rules are
//! `voice_core::quieter`'s. On a thread of its own, so a dictation never waits for it.
//!
//! While it's low, what it was is in a file beside the settings. Loudpaper puts it back when it closes, the speech
//! helper does if Loudpaper ended without warning, and the next Loudpaper if both did.

use crate::settings;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};
use voice_core::quieter::{Next, Quieter, Speaker};

/// Between two steps of a fade.
const STEP: Duration = Duration::from_millis(16);
/// Whether something else plays is looked at this often, in case it starts during a dictation.
const LISTEN_EVERY: Duration = Duration::from_millis(400);
/// A device that went away while it was low is looked for this often.
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// The first notes of the sound a dictation starts with are heard before it's turned down.
const AFTER_CHIME: Duration = Duration::from_millis(250);
/// How long "Try it" keeps it low.
const TRY_FOR: Duration = Duration::from_secs(2);

enum Do {
    Lower {
        share: f32,
        not_in_headphones: bool,
        after: Duration,
        until: Option<Instant>,
    },
    Back,
    /// At once, and says when it has.
    BackNow(Sender<()>),
}

/// What can be done to the sound that comes out now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// Its volume can be changed.
    Works,
    /// A monitor or dock with no volume of its own that apps can change, by name.
    Fixed(String),
    Nothing,
}

/// Where sound comes out.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Device {
    uid: String,
    headphones: bool,
    bluetooth: bool,
}

/// The computer's sound, or a made-up one in tests.
trait Room: Speaker {
    /// Where sound comes out now, if its volume can be changed.
    fn output(&self) -> Option<Device>;
    /// Whether any app but this one has sound going out.
    fn others_play(&self) -> bool;
}

fn thread_of() -> Option<&'static Sender<Do>> {
    static THREAD: OnceLock<Option<Sender<Do>>> = OnceLock::new();
    THREAD
        .get_or_init(|| {
            let (send, asked) = channel();
            let started = thread::Builder::new().name("quieter".into()).spawn(move || {
                if let Some(file) = file() {
                    run(&asked, system::Sound, &file);
                }
            });
            started.inspect_err(|error| eprintln!("quieter: {error}")).ok().map(|_| send)
        })
        .as_ref()
}

fn ask(what: Do) {
    if let Some(thread) = thread_of() {
        let _ = thread.send(what);
    }
}

/// Puts back what a Loudpaper that ended without warning left low.
pub fn start() {
    if file().is_some_and(|file| file.exists()) {
        ask(Do::Back);
    }
}

/// A dictation began. `bluetooth`: its microphone is, and then its headphones change to a volume of their own for as
/// long as it's open, which is left alone.
pub fn dictating(bluetooth: bool) {
    let saved = settings::load();
    let Some(share) = saved.quiet_share() else { return };
    if bluetooth && system::Sound.output().is_some_and(|device| device.bluetooth) {
        return;
    }
    let after = if saved.sounds && !crate::sounds::hushed() { AFTER_CHIME } else { Duration::ZERO };
    ask(Do::Lower { share, not_in_headphones: saved.not_in_headphones, after, until: None });
}

/// It's over, however it ended.
pub fn over() {
    ask(Do::Back);
}

/// Turns it down for a moment, to hear what the choice does.
pub fn try_it() {
    if let Some(share) = settings::load().quiet_share() {
        let until = Some(Instant::now() + TRY_FOR);
        ask(Do::Lower { share, not_in_headphones: false, after: Duration::ZERO, until });
    }
}

/// Loudpaper is closing: waits for the volume to be back, not for long.
pub fn close() {
    let (done, wait) = channel();
    ask(Do::BackNow(done));
    let _ = wait.recv_timeout(Duration::from_millis(500));
}

/// For the speech helper, once nobody asks it anything more: if that's because Loudpaper is gone, puts the volume back.
#[cfg(unix)]
pub fn after_loudpaper() {
    let Some(file) = file() else { return };
    let Some(mut quieter) = left(&file) else { return };
    // the pipe closes a moment before the system says whose child this is now
    if (0..20).any(|_| {
        thread::sleep(Duration::from_millis(25));
        std::os::unix::process::parent_id() == 1
    }) {
        quieter.back_now(&mut system::Sound);
        keep(&quieter, &file);
        eprintln!("quieter: Loudpaper ended without warning; the volume is back");
    }
}

/// Nothing is lowered there yet.
#[cfg(not(unix))]
pub fn after_loudpaper() {}

/// What Settings can say of the sound that comes out now.
pub fn out() -> Out {
    system::out()
}

fn file() -> Option<PathBuf> {
    settings::beside("Volume to put back.txt")
}

fn left(file: &Path) -> Option<Quieter> {
    let quieter = Quieter::left(&fs::read_to_string(file).ok()?);
    quieter.is_low().then_some(quieter)
}

/// Keeps what's to be put back in the file, or removes the file once there's nothing. Whether it could.
fn keep(quieter: &Quieter, file: &Path) -> bool {
    match quieter.record() {
        Some(record) => fs::write(file, record).inspect_err(|error| eprintln!("quieter: {error}")).is_ok(),
        None => fs::remove_file(file).is_ok() || !file.exists(),
    }
}

/// What's wanted while a dictation goes on.
struct Wanted {
    share: f32,
    not_in_headphones: bool,
    from: Instant,
    until: Option<Instant>,
}

fn run(asked: &Receiver<Do>, mut sound: impl Room, file: &Path) {
    let mut quieter = left(file).unwrap_or_default();
    let mut wanted: Option<Wanted> = None;
    // it's tried once a dictation: what they change after that is theirs
    let mut lowered = false;
    let mut kept = quieter.record();
    loop {
        let next = quieter.tend(&mut sound);
        if kept != quieter.record() {
            keep(&quieter, file);
            kept = quieter.record();
        }
        if let Some(want) = &wanted {
            let now = Instant::now();
            if want.until.is_some_and(|until| now >= until) {
                wanted = None;
                quieter.back();
                continue;
            }
            if !lowered
                && now >= want.from
                && let Some(device) = sound.output()
                && !(want.not_in_headphones && device.headphones)
                && sound.others_play()
            {
                lowered = quieter.lower(&sound, &device.uid, want.share);
                // never turned down unless what it was is safe
                if lowered && !keep(&quieter, file) {
                    quieter = Quieter::default();
                    wanted = None;
                }
                kept = quieter.record();
                continue;
            }
        }
        let wait = match next {
            Next::Fading => STEP,
            _ if wanted.is_some() && !lowered => {
                let begins =
                    wanted.as_ref().map_or(Duration::ZERO, |w| w.from.saturating_duration_since(Instant::now()));
                if begins.is_zero() { LISTEN_EVERY } else { begins }
            }
            // once more, for the device to say what it was set to; then until it's over
            Next::Low if wanted.as_ref().is_some_and(|w| w.until.is_none()) => LOOK_EVERY,
            Next::Low => STEP * 3,
            Next::Away => LOOK_EVERY,
            Next::Free => match wanted.as_ref().and_then(|w| w.until) {
                Some(until) => until.saturating_duration_since(Instant::now()),
                None => Duration::from_secs(3600),
            },
        };
        match asked.recv_timeout(wait) {
            Ok(Do::Lower { share, not_in_headphones, after, until }) => {
                // the microphone was changed during a dictation: it goes on as it was
                if wanted.is_none() || until.is_some() {
                    lowered = false;
                }
                wanted = Some(Wanted { share, not_in_headphones, from: Instant::now() + after, until });
            }
            Ok(Do::Back) => {
                wanted = None;
                lowered = false;
                quieter.back();
            }
            Ok(Do::BackNow(done)) => {
                wanted = None;
                quieter.back_now(&mut sound);
                keep(&quieter, file);
                kept = quieter.record();
                let _ = done.send(());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::{Device, Out, Room};
    use core_foundation::{
        base::TCFType,
        string::{CFString, CFStringRef},
    };
    use std::{ffi::c_void, ptr};
    use voice_core::quieter::Speaker;

    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }

    const fn code(name: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*name)
    }
    const SYSTEM: u32 = 1;
    const GLOBAL: u32 = code(b"glob");
    const OUTPUT: u32 = code(b"outp");
    /// The one volume the Mac's own keys and slider change, whatever a device has for it.
    const VOLUME: u32 = code(b"vmvc");
    const DEFAULT_OUTPUT: u32 = code(b"dOut");
    const FROM_UID: u32 = code(b"uidd");
    const UID: u32 = code(b"uid ");
    const NAME: u32 = code(b"lnam");
    const TRANSPORT: u32 = code(b"tran");
    const SOURCE: u32 = code(b"ssrc");
    const STREAMS: u32 = code(b"stm#");
    const PROCESSES: u32 = code(b"prs#");
    const PID: u32 = code(b"ppid");
    const RUNNING_OUTPUT: u32 = code(b"piro");

    // the volume of any device, by one name, is AudioToolbox's to add
    #[link(name = "AudioToolbox", kind = "framework")]
    unsafe extern "C" {}
    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectHasProperty(object: u32, address: *const Address) -> u8;
        fn AudioObjectIsPropertySettable(object: u32, address: *const Address, settable: *mut u8) -> i32;
        fn AudioObjectGetPropertyDataSize(
            object: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
        ) -> i32;
        fn AudioObjectGetPropertyData(
            object: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
            data: *mut c_void,
        ) -> i32;
        fn AudioObjectSetPropertyData(
            object: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: u32,
            data: *const c_void,
        ) -> i32;
    }

    fn at(selector: u32, scope: u32) -> Address {
        Address { selector, scope, element: 0 }
    }

    /// Four bytes of an object's: a number, or a volume as its bits.
    fn number(object: u32, address: &Address, about: Option<&CFString>) -> Option<u32> {
        let text = about.map(CFString::as_concrete_TypeRef);
        let (about_size, about) = match &text {
            Some(text) => (size_of::<CFStringRef>() as u32, ptr::from_ref(text).cast()),
            None => (0, ptr::null()),
        };
        let (mut value, mut size) = (0u32, 4u32);
        // SAFETY: an address, an optional CFString and room for the four bytes it's told of
        let status = unsafe {
            AudioObjectGetPropertyData(object, address, about_size, about, &mut size, (&raw mut value).cast())
        };
        (status == 0 && size == 4).then_some(value)
    }

    fn size(object: u32, address: &Address) -> usize {
        let mut size = 0;
        // SAFETY: somewhere to put the size
        let status = unsafe { AudioObjectGetPropertyDataSize(object, address, 0, ptr::null(), &mut size) };
        if status == 0 { size as usize } else { 0 }
    }

    fn text(object: u32, selector: u32) -> Option<String> {
        let (mut text, mut size): (CFStringRef, u32) = (ptr::null(), size_of::<CFStringRef>() as u32);
        // SAFETY: room for the one pointer it's told of
        let status = unsafe {
            AudioObjectGetPropertyData(object, &at(selector, GLOBAL), 0, ptr::null(), &mut size, (&raw mut text).cast())
        };
        // SAFETY: a Get of a CFString property hands over a reference
        (status == 0 && !text.is_null()).then(|| unsafe { CFString::wrap_under_create_rule(text) }.to_string())
    }

    fn default_output() -> Option<u32> {
        number(SYSTEM, &at(DEFAULT_OUTPUT, GLOBAL), None).filter(|device| *device != 0)
    }

    fn device(uid: &str) -> Option<u32> {
        number(SYSTEM, &at(FROM_UID, GLOBAL), Some(&CFString::new(uid))).filter(|device| *device != 0)
    }

    fn has_volume(device: u32) -> bool {
        let (address, mut settable) = (at(VOLUME, OUTPUT), 0);
        // SAFETY: an address and room for the one byte of the answer
        unsafe {
            AudioObjectHasProperty(device, &address) != 0
                && AudioObjectIsPropertySettable(device, &address, &mut settable) == 0
                && settable != 0
        }
    }

    pub fn out() -> Out {
        match default_output() {
            None => Out::Nothing,
            Some(device) if has_volume(device) => Out::Works,
            Some(device) => Out::Fixed(text(device, NAME).unwrap_or_else(|| "This speaker".into())),
        }
    }

    pub struct Sound;

    impl Speaker for Sound {
        fn volume(&self, uid: &str) -> Option<f32> {
            let volume = f32::from_bits(number(device(uid)?, &at(VOLUME, OUTPUT), None)?);
            volume.is_finite().then_some(volume)
        }

        fn set(&mut self, uid: &str, volume: f32) {
            let Some(device) = device(uid) else { return };
            let volume = volume.clamp(0., 1.);
            // SAFETY: the four bytes of the volume, as it's told
            let status = unsafe {
                AudioObjectSetPropertyData(device, &at(VOLUME, OUTPUT), 0, ptr::null(), 4, (&raw const volume).cast())
            };
            if status != 0 {
                eprintln!("quieter: the volume didn't change ({status})");
            }
        }
    }

    impl Room for Sound {
        fn output(&self) -> Option<Device> {
            let device = default_output().filter(|device| has_volume(*device))?;
            let transport = number(device, &at(TRANSPORT, GLOBAL), None).map(u32::to_be_bytes);
            let bluetooth = matches!(transport.as_ref(), Some(b"blue" | b"blea"));
            // a USB device with a microphone of its own is a headset
            let headset = transport.as_ref() == Some(b"usb ") && size(device, &at(STREAMS, code(b"inpt"))) > 0;
            let plugged_in = number(device, &at(SOURCE, OUTPUT), None) == Some(code(b"hdpn"));
            Some(Device { uid: text(device, UID)?, headphones: bluetooth || headset || plugged_in, bluetooth })
        }

        fn others_play(&self) -> bool {
            let address = at(PROCESSES, GLOBAL);
            let mut size = size(SYSTEM, &address) as u32;
            let mut ids = vec![0u32; size as usize / 4];
            // SAFETY: room for `size` bytes, as it's told
            let status = unsafe {
                AudioObjectGetPropertyData(SYSTEM, &address, 0, ptr::null(), &mut size, ids.as_mut_ptr().cast())
            };
            ids.truncate(size as usize / 4);
            status == 0
                && ids.into_iter().any(|process| {
                    number(process, &at(RUNNING_OUTPUT, GLOBAL), None).is_some_and(|on| on != 0)
                        && number(process, &at(PID, GLOBAL), None) != Some(std::process::id())
                })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Only looks: nothing is turned down in a test.
        #[test]
        fn the_macs_volume_can_be_read() {
            println!(
                "{:?} {:?} others play: {}",
                out(),
                Sound.output().map(|d| (d.headphones, d.bluetooth)),
                Sound.others_play()
            );
            if let Some(device) = Sound.output() {
                let volume = Sound.volume(&device.uid).expect("a volume");
                assert!((0. ..=1.).contains(&volume));
            }
            assert_eq!(Sound.volume("no such speaker"), None);
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::{Device, Out, Room};
    use voice_core::quieter::Speaker;

    // TODO(windows): IAudioEndpointVolume on the default render device, and IAudioSessionManager2 for who plays
    pub fn out() -> Out {
        Out::Nothing
    }

    pub struct Sound;

    impl Speaker for Sound {
        fn volume(&self, _: &str) -> Option<f32> {
            None
        }
        fn set(&mut self, _: &str, _: f32) {}
    }

    impl Room for Sound {
        fn output(&self) -> Option<Device> {
            None
        }
        fn others_play(&self) -> bool {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct Made {
        volume: f32,
        playing: bool,
        headphones: bool,
        /// Every volume it was set to.
        set: Vec<f32>,
    }

    #[derive(Clone)]
    struct MadeRoom(Arc<Mutex<Made>>);

    impl Speaker for MadeRoom {
        fn volume(&self, uid: &str) -> Option<f32> {
            (uid == "made up").then(|| self.0.lock().unwrap().volume)
        }
        fn set(&mut self, _: &str, volume: f32) {
            let mut made = self.0.lock().unwrap();
            made.volume = volume;
            made.set.push(volume);
        }
    }

    impl Room for MadeRoom {
        fn output(&self) -> Option<Device> {
            let headphones = self.0.lock().unwrap().headphones;
            Some(Device { uid: "made up".into(), headphones, bluetooth: false })
        }
        fn others_play(&self) -> bool {
            self.0.lock().unwrap().playing
        }
    }

    struct Tried {
        room: MadeRoom,
        ask: Sender<Do>,
        file: PathBuf,
    }

    impl Tried {
        fn new(name: &str, playing: bool, left: Option<(&str, f32)>) -> Self {
            let file = std::env::temp_dir().join(format!("loudpaper-quieter-{name}-{}", std::process::id()));
            let _ = fs::remove_file(&file);
            let volume = left.map_or(0.5, |(record, volume)| {
                fs::write(&file, record).unwrap();
                volume
            });
            let made = Made { volume, playing, headphones: false, set: Vec::new() };
            let room = MadeRoom(Arc::new(Mutex::new(made)));
            let (ask, asked) = channel();
            let (its, kept) = (room.clone(), file.clone());
            thread::spawn(move || run(&asked, its, &kept));
            Self { room, ask, file }
        }
        fn lower(&self, not_in_headphones: bool, until: Option<Instant>) {
            self.ask.send(Do::Lower { share: 0.2, not_in_headphones, after: Duration::ZERO, until }).unwrap();
        }
        /// Waits for the volume, generously: tests share the computer.
        fn becomes(&self, volume: f32) {
            let by = Instant::now() + Duration::from_secs(10);
            while (self.room.0.lock().unwrap().volume - volume).abs() > 0.001 {
                assert!(Instant::now() < by, "never {volume}");
                thread::sleep(Duration::from_millis(5));
            }
        }
        fn no_file(&self) {
            let by = Instant::now() + Duration::from_secs(5);
            while self.file.exists() {
                assert!(Instant::now() < by, "the file stays");
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    #[test]
    fn a_dictation_turns_it_down_and_back() {
        let tried = Tried::new("dictation", true, None);
        tried.lower(false, None);
        tried.becomes(0.1);
        assert!(tried.file.exists(), "kept, in case Loudpaper ends");
        tried.ask.send(Do::Back).unwrap();
        tried.becomes(0.5);
        tried.no_file();
        // trying it comes back by itself
        tried.lower(false, Some(Instant::now() + Duration::from_millis(600)));
        tried.becomes(0.1);
        tried.becomes(0.5);
        tried.no_file();
        // and closing in the middle puts it back before it answers
        tried.lower(false, None);
        tried.becomes(0.1);
        let (done, wait) = channel();
        tried.ask.send(Do::BackNow(done)).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(tried.room.0.lock().unwrap().volume, 0.5);
        assert!(!tried.file.exists());
    }

    #[test]
    fn nothing_playing_or_headphones_is_left_alone() {
        let tried = Tried::new("alone", false, None);
        tried.lower(false, None);
        thread::sleep(Duration::from_millis(100));
        assert!(tried.room.0.lock().unwrap().set.is_empty());
        // a video begins while they talk
        tried.room.0.lock().unwrap().playing = true;
        tried.becomes(0.1);
        tried.ask.send(Do::Back).unwrap();
        tried.becomes(0.5);
        tried.no_file();
        tried.room.0.lock().unwrap().headphones = true;
        tried.room.0.lock().unwrap().set.clear();
        tried.lower(true, None);
        thread::sleep(Duration::from_millis(200));
        assert!(tried.room.0.lock().unwrap().set.is_empty());
    }

    #[test]
    fn what_they_change_meanwhile_stays_for_the_whole_dictation() {
        let tried = Tried::new("theirs", true, None);
        tried.lower(false, None);
        tried.becomes(0.1);
        thread::sleep(Duration::from_millis(50));
        tried.room.0.lock().unwrap().volume = 0.3;
        // another microphone is chosen, and it's over
        tried.lower(false, None);
        thread::sleep(Duration::from_millis(100));
        tried.ask.send(Do::Back).unwrap();
        tried.no_file();
        assert_eq!(tried.room.0.lock().unwrap().volume, 0.3);
    }

    #[test]
    fn one_that_ended_without_warning_is_put_right() {
        let tried = Tried::new("left", false, Some(("made up\n0.8\n0.16\nlow\n", 0.16)));
        tried.ask.send(Do::Back).unwrap();
        tried.becomes(0.8);
        tried.no_file();
    }
}
