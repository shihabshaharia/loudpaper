//! The copy from the Microsoft Store. Windows keeps what it writes apart, opens it at login in a way of its own, and the
//! Store brings its new versions.

use std::sync::OnceLock;

/// Whether this copy came as a package of the Store's.
pub fn is_from_store() -> bool {
    static IS: OnceLock<bool> = OnceLock::new();
    *IS.get_or_init(system::is_packaged)
}

#[cfg(windows)]
mod system {
    use windows::Win32::{Foundation::APPMODEL_ERROR_NO_PACKAGE, Storage::Packaging::Appx::GetCurrentPackageFullName};

    pub fn is_packaged() -> bool {
        let mut length = 0;
        // SAFETY: with no place to put the name it only says how long it is, or that there's none
        unsafe { GetCurrentPackageFullName(&mut length, None) != APPMODEL_ERROR_NO_PACKAGE }
    }
}

#[cfg(not(windows))]
mod system {
    pub fn is_packaged() -> bool {
        false
    }
}

/// Opening at login, as Windows has it for a package: the task named in scripts/store/AppxManifest.xml.
#[cfg(windows)]
pub mod at_login {
    use crate::login_item::State;
    use std::thread;
    use windows::{
        ApplicationModel::{Activation::ActivationKind, AppInstance, StartupTask, StartupTaskState},
        core::{HSTRING, Result},
    };

    const TASK: &str = "LoudpaperAtLogin";

    /// On a thread of its own: Windows answers later, and a window's thread may not wait for that.
    fn ask<T: Send + 'static>(what: fn(StartupTask) -> Result<T>) -> Result<T> {
        let asked = thread::spawn(move || what(StartupTask::GetAsync(&HSTRING::from(TASK))?.join()?));
        asked.join().unwrap_or_else(|_| Err(windows::core::Error::empty()))
    }

    fn known(state: StartupTaskState) -> State {
        match state {
            StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy => State::On,
            // turned off in Windows' own list, where only the person can turn it on again
            StartupTaskState::DisabledByUser | StartupTaskState::DisabledByPolicy => State::Blocked,
            _ => State::Off,
        }
    }

    pub fn state() -> State {
        ask(|task| task.State()).map_or(State::Off, known)
    }

    pub fn set(on: bool) -> std::result::Result<(), String> {
        let done = if on {
            ask(|task| task.RequestEnableAsync()?.join()).map(|state| known(state) == State::On)
        } else {
            ask(|task| task.Disable()).map(|()| true)
        };
        match done {
            Ok(true) => Ok(()),
            Ok(false) => Err("it’s turned off in Settings, under Apps, Startup".into()),
            Err(error) => Err(error.message()),
        }
    }

    pub fn opened() -> bool {
        AppInstance::GetActivatedEventArgs()
            .and_then(|how| how.Kind())
            .is_ok_and(|kind| kind == ActivationKind::StartupTask)
    }
}

/// Run as the package by scripts/store/try.ps1.
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::login_item::{self, State};

    #[test]
    #[ignore = "only as the Store's package"]
    fn it_opens_at_login_only_when_asked_to() {
        assert!(is_from_store());
        assert!(!at_login::opened());
        assert_eq!(at_login::state(), State::Off);
        login_item::set(true).unwrap();
        assert_eq!(at_login::state(), State::On);
        login_item::set(false).unwrap();
        assert_eq!(at_login::state(), State::Off);
    }
}
