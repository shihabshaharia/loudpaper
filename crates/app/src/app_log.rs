// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! What the app says of itself, kept from one run to the next: opened from Applications its stderr goes nowhere, so
//! what went wrong in a meeting was gone by the time anyone looked.
//!
//! `~/Library/Logs/Loudpaper/Loudpaper.log`, and the one before it. Never what was said, who said it, or a folder's name:
//! [`file_name`] is what's written of a meeting.

#[cfg(target_os = "macos")]
use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

/// Past this many bytes a new one is started, and the one before the last goes.
const MOST: u64 = 2_000_000;
const LOOK_EVERY: Duration = Duration::from_secs(60);

/// A meeting's file without its folders: they can be named after a client.
pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| "a file".into(), |name| name.to_string_lossy().into_owned())
}

/// Keeps what goes to stderr from here on, if it would be lost: run from a terminal, or with `open --stderr`, it goes
/// where it was sent.
pub fn keep() {
    if !is_lost() {
        return;
    }
    let name = if crate::settings::is_test_copy() { "Loudpaper Test" } else { "Loudpaper" };
    let folder = if cfg!(target_os = "macos") {
        std::env::home_dir().map(|home| home.join("Library/Logs"))
    } else {
        crate::store::local_data()
    };
    let Some(file) = folder.map(|folder| folder.join(name).join("Loudpaper.log")) else { return };
    if start(&file).is_err() {
        return;
    }
    eprintln!("loudpaper {} started, {}", env!("CARGO_PKG_VERSION"), now());
    // straight into the file, so nothing said just before a crash is lost; the time goes in between
    thread::spawn(move || {
        let mut marked = size(&file);
        loop {
            thread::sleep(LOOK_EVERY);
            // a cleaning app took it: what's said after would go to a file nobody can open
            if !file.exists() {
                if start(&file).is_ok() {
                    eprintln!("loudpaper {}, a new log, {}", env!("CARGO_PKG_VERSION"), now());
                }
                marked = size(&file);
                continue;
            }
            let long = size(&file);
            if long == marked {
                continue;
            }
            eprintln!("-- {}", now());
            if long > MOST {
                let _ = start(&file);
            }
            marked = size(&file);
        }
    });
}

fn size(file: &Path) -> u64 {
    fs::metadata(file).map_or(0, |m| m.len())
}

/// Whether stderr is `/dev/null`.
#[cfg(target_os = "macos")]
fn is_lost() -> bool {
    let (Ok(null), Ok(stderr)) = (fs::metadata("/dev/null"), fs::metadata("/dev/fd/2")) else { return false };
    null.rdev() == stderr.rdev() && null.ino() == stderr.ino()
}

/// Whether there's no console and nothing it was sent to, as when it's opened with a click.
#[cfg(not(target_os = "macos"))]
fn is_lost() -> bool {
    use std::os::windows::io::AsRawHandle;
    io::stderr().as_raw_handle().is_null()
}

/// Sends stderr to the end of `file`, after putting a long one aside.
#[cfg(target_os = "macos")]
fn start(file: &Path) -> io::Result<()> {
    let log = open(file)?;
    // SAFETY: two open descriptors; the file's own is closed after, and the copy at 2 stays
    if unsafe { dup2(log.as_raw_fd(), 2) } < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

#[cfg(not(target_os = "macos"))]
fn start(file: &Path) -> io::Result<()> {
    use std::os::windows::io::IntoRawHandle;
    use windows::Win32::{
        Foundation::HANDLE,
        System::Console::{STD_ERROR_HANDLE, SetStdHandle},
    };
    // left open: it's where stderr goes for as long as the app runs
    let log = HANDLE(open(file)?.into_raw_handle());
    // SAFETY: an open file's own handle
    unsafe { SetStdHandle(STD_ERROR_HANDLE, log) }.map_err(io::Error::other)
}

fn open(file: &Path) -> io::Result<File> {
    fs::create_dir_all(file.parent().unwrap_or(Path::new("/")))?;
    if size(file) > MOST {
        fs::rename(file, before(file))?;
    }
    let mut log = OpenOptions::new().create(true).append(true).open(file)?;
    log.flush()?;
    Ok(log)
}

fn before(file: &Path) -> PathBuf {
    file.with_extension("before.log")
}

/// The date and time, as this Mac has it.
fn now() -> String {
    #[cfg(not(target_os = "macos"))]
    {
        // SAFETY: takes nothing, and gives back plain numbers
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        format!("{}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
    }
    #[cfg(target_os = "macos")]
    let out = std::process::Command::new("/bin/date").arg("+%Y-%m-%d %H:%M:%S").output();
    #[cfg(target_os = "macos")]
    out.map_or_else(|_| "?".into(), |out| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn dup2(from: i32, to: i32) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_log_is_put_aside_and_a_short_one_added_to() {
        let folder = std::env::temp_dir().join(format!("loudpaper-log-{}", std::process::id()));
        let file = folder.join("Loudpaper.log");
        writeln!(open(&file).unwrap(), "one").unwrap();
        writeln!(open(&file).unwrap(), "two").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "one\ntwo\n");
        fs::write(&file, vec![b'.'; MOST as usize + 1]).unwrap();
        writeln!(open(&file).unwrap(), "three").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "three\n");
        assert_eq!(size(&before(&file)), MOST + 1);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_folder_isnt_named_in_it() {
        assert_eq!(
            file_name(Path::new("/x/Meetings/Client/Meeting 2026-12-02 14.00.md")),
            "Meeting 2026-12-02 14.00.md"
        );
    }
}
