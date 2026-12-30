// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Watches which apps use the microphone and play sound, once a second, to tell when a call begins and ends. macOS
//! says so without any permission, and nothing is opened or heard.

use std::{
    sync::mpsc::{Receiver, channel},
    thread,
    time::Duration,
};
use voice_core::calls::Using;

const EVERY: Duration = Duration::from_secs(1);

/// Looks until dropped.
pub struct CallWatch {
    looks: Receiver<Vec<Using>>,
}

impl CallWatch {
    pub fn start() -> Self {
        let (send, looks) = channel();
        // the answers come from another process, about a hundredth of a second for all: never on the app's own thread
        thread::spawn(move || {
            let mut last = Vec::new();
            loop {
                if let Some(using) = look() {
                    if using != last {
                        eprintln!("calls: {using:?}");
                        last.clone_from(&using);
                    }
                    if send.send(using).is_err() {
                        return;
                    }
                }
                thread::sleep(EVERY);
            }
        });
        Self { looks }
    }

    /// The looks since the last call, oldest first.
    pub fn looks(&self) -> Vec<Vec<Using>> {
        self.looks.try_iter().collect()
    }
}

/// `LOUDPAPER_PRETEND_CALL`: a file naming the app in a call (its bundle identifier), or empty: to try the offer without
/// one.
fn look() -> Option<Vec<Using>> {
    let Some(file) = std::env::var_os("LOUDPAPER_PRETEND_CALL") else { return system::look() };
    let app = voice_core::calls::CallApp::of(std::fs::read_to_string(file).unwrap_or_default().trim());
    Some(app.map(|app| Using { app, microphone: true, sound: true }).into_iter().collect())
}

#[cfg(target_os = "macos")]
mod system {
    use core_foundation::{
        base::TCFType,
        string::{CFString, CFStringRef},
    };
    use objc2_app_kit::NSRunningApplication;
    use std::{
        ffi::{c_char, c_void},
        ptr,
    };
    use voice_core::calls::{CallApp, Using};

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
    const PROCESSES: u32 = code(b"prs#");
    const PID: u32 = code(b"ppid");
    const BUNDLE: u32 = code(b"pbid");
    const RUNNING_INPUT: u32 = code(b"piri");
    const RUNNING_OUTPUT: u32 = code(b"piro");

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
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
    }
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    fn address(selector: u32) -> Address {
        Address { selector, scope: code(b"glob"), element: 0 }
    }

    /// A property four bytes long.
    fn number(object: u32, selector: u32) -> Option<u32> {
        let (mut value, mut size) = (0u32, 4u32);
        // SAFETY: room for the four bytes it's told of
        let status = unsafe {
            AudioObjectGetPropertyData(object, &address(selector), 0, ptr::null(), &mut size, (&raw mut value).cast())
        };
        (status == 0).then_some(value)
    }

    fn processes() -> Option<Vec<u32>> {
        let mut size = 0;
        // SAFETY: somewhere to put the size
        let status = unsafe { AudioObjectGetPropertyDataSize(SYSTEM, &address(PROCESSES), 0, ptr::null(), &mut size) };
        if status != 0 {
            return None;
        }
        let mut ids = vec![0u32; size as usize / 4];
        // SAFETY: room for `size` bytes, as it's told
        let status = unsafe {
            AudioObjectGetPropertyData(SYSTEM, &address(PROCESSES), 0, ptr::null(), &mut size, ids.as_mut_ptr().cast())
        };
        // fewer if one ended between the two calls
        ids.truncate(size as usize / 4);
        (status == 0).then_some(ids)
    }

    fn bundle(process: u32) -> Option<String> {
        let (mut text, mut size): (CFStringRef, u32) = (ptr::null(), size_of::<CFStringRef>() as u32);
        // SAFETY: room for the one pointer it's told of
        let status = unsafe {
            AudioObjectGetPropertyData(process, &address(BUNDLE), 0, ptr::null(), &mut size, (&raw mut text).cast())
        };
        // SAFETY: a Get of a CFString property hands over a reference
        (status == 0 && !text.is_null()).then(|| unsafe { CFString::wrap_under_create_rule(text) }.to_string())
    }

    /// The app a system process works for: Safari's sound is played by "com.apple.WebKit.GPU". There is no public way
    /// to ask; the one used here is looked up, and done without if it's gone.
    fn works_for(pid: i32) -> Option<String> {
        const ANYWHERE: *mut c_void = -2isize as *mut c_void;
        type Responsible = unsafe extern "C" fn(i32) -> i32;
        // SAFETY: the symbol is used only if it's there, as the function it has been since macOS 10.14
        let pid = unsafe {
            let symbol = dlsym(ANYWHERE, c"responsibility_get_pid_responsible_for_pid".as_ptr());
            if symbol.is_null() {
                return None;
            }
            std::mem::transmute::<*mut c_void, Responsible>(symbol)(pid)
        };
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
        Some(app.bundleIdentifier()?.to_string())
    }

    /// What the apps calls are made in do with sound now. `None` if macOS didn't say.
    pub fn look() -> Option<Vec<Using>> {
        // this thread has no pool of its own, and looks all day
        objc2::rc::autoreleasepool(|_| look_once())
    }

    fn look_once() -> Option<Vec<Using>> {
        let using = processes()?.into_iter().filter_map(|process| {
            let on = |selector| number(process, selector).is_some_and(|on| on != 0);
            let (microphone, sound) = (on(RUNNING_INPUT), on(RUNNING_OUTPUT));
            if !microphone && !sound {
                return None;
            }
            let app = bundle(process).and_then(|id| CallApp::of(&id)).or_else(|| {
                let app = works_for(number(process, PID)?.cast_signed())?;
                CallApp::of(&app)
            })?;
            Some(Using { app, microphone, sound })
        });
        Some(using.collect())
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn macos_says_who_uses_sound() {
            let processes = super::processes().expect("a list");
            assert!(processes.iter().filter_map(|&p| super::bundle(p)).any(|id| id.starts_with("com.apple.")));
            let pid = super::number(processes[0], super::PID).expect("a process");
            // whichever app it is, if any: asking is what may go wrong
            super::works_for(pid.cast_signed());
            assert!(super::look().is_some());
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use voice_core::calls::Using;

    // TODO(windows): IAudioSessionManager2 lists the sessions of each app
    pub fn look() -> Option<Vec<Using>> {
        Some(Vec::new())
    }
}
