// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Opening by itself when the Mac starts. macOS keeps the list (System Settings > General > Login Items); it's only
//! changed when the person turns it on or off in Settings.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    On,
    Off,
    /// Asked for, and turned off in System Settings: only turned on again there.
    Blocked,
}

/// `None` outside the app bundle: a bare binary can't be opened at login. Nor in a copy to try beside the real one.
pub fn state() -> Option<State> {
    crate::onboarding::bundle().filter(|_| !crate::settings::is_test_copy()).map(|_| system::state())
}

pub fn set(on: bool) -> Result<(), String> {
    system::set(on)
}

/// Whether macOS opened the app now because the Mac started, not the person. Only known while the app starts.
pub fn opened_at_login() -> bool {
    system::opened_at_login()
}

#[cfg(target_os = "macos")]
mod system {
    use super::State;
    use objc2::{class, msg_send, rc::Retained, runtime::NSObject};
    use objc2_foundation::NSError;

    #[link(name = "ServiceManagement", kind = "framework")]
    unsafe extern "C" {}

    fn service() -> Retained<NSObject> {
        // SAFETY: a class method of macOS 13 and later that returns the service for this app
        unsafe { msg_send![class!(SMAppService), mainAppService] }
    }

    pub fn state() -> State {
        // SAFETY: a property, an NSInteger: 0 never asked for, 1 on, 2 waiting for System Settings, 3 not found
        let status: isize = unsafe { msg_send![&*service(), status] };
        match status {
            1 => State::On,
            2 => State::Blocked,
            _ => State::Off,
        }
    }

    pub fn opened_at_login() -> bool {
        let code = |text: &[u8; 4]| u32::from_be_bytes(*text);
        // SAFETY: the event the app is being opened with, if any, and the reason in it: both may be missing. Four-letter
        // codes are 32-bit numbers.
        unsafe {
            let manager: Option<Retained<NSObject>> = msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
            let event: Option<Retained<NSObject>> = manager.and_then(|m| msg_send![&*m, currentAppleEvent]);
            let Some(event) = event else { return false };
            let id: u32 = msg_send![&*event, eventID];
            let why: Option<Retained<NSObject>> = msg_send![&*event, paramDescriptorForKeyword: code(b"prdt")];
            let why: u32 = why.map_or(0, |why| msg_send![&*why, enumCodeValue]);
            id == code(b"oapp") && why == code(b"lgit")
        }
    }

    pub fn set(on: bool) -> Result<(), String> {
        let service = service();
        // SAFETY: both take where to put an error, and return whether it went well
        let done: Result<(), Retained<NSError>> = unsafe {
            if on {
                msg_send![&*service, registerAndReturnError: _]
            } else {
                msg_send![&*service, unregisterAndReturnError: _]
            }
        };
        done.map_err(|error| error.localizedDescription().to_string())
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::State;

    /// What the person's own programs that start with Windows are listed under.
    const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Loudpaper";
    /// How it's opened then, with no window.
    const QUIETLY: &str = "--at-login";

    fn reg(args: &[&str]) -> bool {
        let done = crate::helper(r"C:\Windows\System32\reg.exe").args(args).output();
        done.is_ok_and(|out| out.status.success())
    }

    pub fn state() -> State {
        #[cfg(windows)]
        if crate::store::is_from_store() {
            return crate::store::at_login::state();
        }
        if reg(&["query", RUN, "/v", NAME]) { State::On } else { State::Off }
    }

    pub fn set(on: bool) -> Result<(), String> {
        #[cfg(windows)]
        if crate::store::is_from_store() {
            return crate::store::at_login::set(on);
        }
        let done = if on {
            let program = std::env::current_exe().map_err(|error| error.to_string())?;
            let opens = format!("\"{}\" {QUIETLY}", program.display());
            reg(&["add", RUN, "/v", NAME, "/t", "REG_SZ", "/d", &opens, "/f"])
        } else {
            state() == State::Off || reg(&["delete", RUN, "/v", NAME, "/f"])
        };
        if done { Ok(()) } else { Err("Windows didn't change it".into()) }
    }

    pub fn opened_at_login() -> bool {
        #[cfg(windows)]
        if crate::store::is_from_store() {
            return crate::store::at_login::opened();
        }
        std::env::args().any(|arg| arg == QUIETLY)
    }
}
