// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Quit in the Dock, as Cmd-Q, only closes the window: dictation and a meeting's notes go on from the menu bar, where
//! Quit Completely ends the app. macOS logging out, and a script asking it to quit, still end it.

use crate::updates::place::{self, Then};
use std::sync::atomic::{AtomicBool, Ordering};

static ASKED: AtomicBool = AtomicBool::new(false);

/// Whether the Dock asked since the last time: then the window is to be closed.
pub fn asked() -> bool {
    ASKED.swap(false, Ordering::Relaxed)
}

/// Quit Completely was chosen.
static COMPLETELY: AtomicBool = AtomicBool::new(false);
/// And the app is to open again.
static AGAIN: AtomicBool = AtomicBool::new(false);

/// Ends the app, once a meeting's notes are safe: the app asks first while it takes any.
pub fn completely() {
    AGAIN.store(false, Ordering::Relaxed);
    COMPLETELY.store(true, Ordering::Relaxed);
}

/// The same, and opens it again.
pub fn restart() {
    AGAIN.store(true, Ordering::Relaxed);
    COMPLETELY.store(true, Ordering::Relaxed);
}

/// Whether it was chosen since the last time.
pub fn completely_asked() -> bool {
    COMPLETELY.swap(false, Ordering::Relaxed)
}

/// The app ends now: a fresh copy opens a moment later, if that's what they wanted. Only inside the app bundle: a bare
/// binary has nothing to reopen. A new version that waits goes in place first, whether it's to open again or not.
pub fn open_again() {
    let again = AGAIN.swap(false, Ordering::Relaxed);
    if place::hand_over(if again { Then::Open } else { Then::Nothing }) || !again {
        return;
    }
    let Some(bundle) = crate::onboarding::bundle() else {
        return eprintln!("restart: not running from the app bundle");
    };
    let again = if cfg!(windows) {
        std::process::Command::new(bundle.join("loudpaper.exe")).spawn()
    } else {
        std::process::Command::new("sh").args(["-c", "sleep 1; open \"$0\""]).arg(bundle).spawn()
    };
    if let Err(error) = again {
        eprintln!("restart: {error}");
    }
}

pub use system::watch;

#[cfg(target_os = "macos")]
mod system {
    use super::{ASKED, Ordering};
    use objc2::{
        class, ffi, msg_send,
        rc::Retained,
        runtime::{AnyObject, Imp, NSObject, Sel},
        sel,
    };
    use objc2_app_kit::NSRunningApplication;

    const DOCK: &str = "com.apple.dock";
    /// NSTerminateCancel and NSTerminateNow
    const STAY: usize = 0;
    const QUIT: usize = 1;

    /// From now on the Dock's Quit is [`super::asked`] and not obeyed. Call once the app runs.
    pub fn watch() {
        let should: extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize = should_terminate;
        // SAFETY: gpui's delegate has no such method of its own (nothing is replaced if it ever does), and this one has
        // the arguments and answer that AppKit's has: NSUInteger, self, the selector and the app
        unsafe {
            let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let delegate: Option<Retained<AnyObject>> = msg_send![&*app, delegate];
            let Some(delegate) = delegate else { return eprintln!("quitting: no delegate") };
            let imp =
                std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize, Imp>(should);
            let class = std::ptr::from_ref(delegate.class()).cast_mut();
            if !ffi::class_addMethod(class, sel!(applicationShouldTerminate:), imp, c"Q@:@".as_ptr()).as_bool() {
                eprintln!("quitting: the Dock's Quit ends the app");
            }
        }
    }

    extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: *mut AnyObject) -> usize {
        if !from_the_dock() {
            return QUIT;
        }
        ASKED.store(true, Ordering::Relaxed);
        STAY
    }

    /// Whether it's the Dock's Quit, or Cmd-Q among the apps Cmd-Tab shows, which is the Dock's too.
    fn from_the_dock() -> bool {
        let code = |text: &[u8; 4]| u32::from_be_bytes(*text);
        // SAFETY: the event being handled, if any, and who sent it: both may be missing. Four-letter codes are 32-bit
        // numbers.
        let sender: i32 = unsafe {
            let manager: Option<Retained<NSObject>> = msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
            let event: Option<Retained<NSObject>> = manager.and_then(|m| msg_send![&*m, currentAppleEvent]);
            let Some(event) = event else { return false };
            let sender: Option<Retained<NSObject>> = msg_send![&*event, attributeDescriptorForKeyword: code(b"spid")];
            sender.map_or(0, |sender| msg_send![&*sender, int32Value])
        };
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(sender);
        app.and_then(|app| app.bundleIdentifier()).is_some_and(|id| id.to_string() == DOCK)
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    pub fn watch() {}
}
