// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Gets a new Loudpaper from GitHub, makes sure it's really ours, and puts it in place of this one once this one has
//! closed. A copy that's still open when its files change may lose the right to paste.
//!
//! Every release is signed with the same key, which only its maker has. What was downloaded is only ever opened when it
//! holds that signature, is the version it was offered as, and is newer than this one. The same signature is what macOS
//! knows the app by, so the microphone, Accessibility and the rest stay allowed.

use crate::{onboarding::bundle, settings};
use std::{
    fs, io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use voice_core::versions::Version;

/// The certificate every release is signed with, by its fingerprint: scripts/release-mac.sh. With another one, nobody
/// who has Loudpaper would get a new version by itself again, and macOS would forget what they allowed it.
const SIGNED_WITH: &str = "9ac5b68eb9e226eedb907fb2e3322cb0b2a7ffa5";
const DOWNLOADS: &str = "https://github.com/shihabshaharia/loudpaper/releases/download";
/// Many times what one is.
const MOST_BYTES: &str = "300000000";
/// How the app is started to put a new version in place, and then opened if nobody's there to see a window.
pub const PUT_IN_PLACE: &str = "--put-in-place";
pub const QUIETLY: &str = "--after-update";
/// How long the copy that's closing has, and the new one to say it's open.
const CLOSES_WITHIN: Duration = Duration::from_secs(60);
const OPENS_WITHIN: Duration = Duration::from_secs(60);
/// By then it at least runs, or it won't.
const RUNS_WITHIN: Duration = Duration::from_secs(15);

/// Why a new version isn't here.
#[derive(Debug, PartialEq, Eq)]
pub enum Trouble {
    /// No answer, or not all of it: worth trying again soon.
    Offline,
    /// It came, and can't be used.
    Unfit(String),
}

/// What happens once the new version is in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Nothing,
    Open,
    /// With no window: the Mac has just started.
    OpenQuietly,
}

impl Then {
    fn word(self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::Open => "open",
            Self::OpenQuietly => "quietly",
        }
    }

    fn from_word(word: &str) -> Self {
        [Self::Open, Self::OpenQuietly].into_iter().find(|then| then.word() == word).unwrap_or(Self::Nothing)
    }
}

/// Where a new version waits. The names have no ".app", so macOS doesn't take what's in them for apps of their own.
struct Places(PathBuf);

impl Places {
    fn new() -> Option<Self> {
        Some(Self(settings::folder()?.join("Update")))
    }

    /// Fetched and checked.
    fn next(&self) -> PathBuf {
        self.0.join("Next")
    }

    /// The one that was there, until the new one has opened.
    fn previous(&self) -> PathBuf {
        self.0.join("Previous")
    }

    /// The disk image, where it's mounted, and what's copied out of it.
    fn half_way(&self) -> (PathBuf, PathBuf, PathBuf) {
        (self.0.join("Loudpaper.dmg"), self.0.join("Disk"), self.0.join("Coming"))
    }

    fn clean(&self) {
        let (image, disk, coming) = self.half_way();
        if disk.exists() {
            run(Command::new("/usr/bin/hdiutil").args(["detach", "-quiet", "-force"]).arg(&disk)).ok();
            // only once nothing is mounted there
            fs::remove_dir(&disk).ok();
        }
        fs::remove_file(&image).ok();
        fs::remove_dir_all(&coming).ok();
    }

    /// The version that was about to be put in place: still there when an older one starts, it didn't work.
    fn trying(&self) -> PathBuf {
        self.0.join("trying.txt")
    }

    /// A version that couldn't be used, not to be fetched again and again.
    fn failed(&self) -> PathBuf {
        self.0.join("failed.txt")
    }

    /// They opened Loudpaper while the new version was going in place: it's opened once it has.
    fn wanted(&self) -> PathBuf {
        self.0.join("wanted")
    }

    /// `version` didn't work: it isn't tried again, and they're told how to get it by hand.
    fn give_up(&self, version: Version) {
        fs::write(self.failed(), version.to_string()).ok();
        fs::remove_file(self.trying()).ok();
        fs::remove_dir_all(self.next()).ok();
    }

    /// The new version is open.
    fn opened(&self) -> PathBuf {
        self.0.join("opened")
    }
}

pub fn own() -> Option<Version> {
    Version::parse(env!("CARGO_PKG_VERSION"))
}

/// Whether `version` can be put in place from here: not when the app is where this person can't change it, runs from
/// the disk image, or that version has failed before. Then they get it by hand.
pub fn can_get(version: Version) -> bool {
    let (Some(places), Some(app)) = (Places::new(), bundle()) else { return false };
    let Some(data) = settings::folder() else { return false };
    read_version(&places.failed()) != Some(version) && can_swap(&app, &data)
}

fn can_swap(app: &Path, data: &Path) -> bool {
    // macOS runs an app nobody has moved since it was downloaded from a folder of its own making
    let borrowed = app.components().any(|part| part.as_os_str() == "AppTranslocation");
    let volume = |path: &Path| fs::metadata(path).ok().map(|meta| meta.dev());
    !borrowed
        && volume(app).is_some_and(|dev| volume(data) == Some(dev))
        && can_write(app)
        && app.parent().is_some_and(can_write)
}

/// The one fetched and waiting, if it's newer than this.
pub fn waiting() -> Option<Version> {
    let version = version_of(&Places::new()?.next())?;
    (version > own()?).then_some(version)
}

/// Clears away what a copy that was closed while it fetched left behind. Not while anything is being fetched.
pub fn tidy() {
    if let Some(places) = Places::new().filter(|places| places.0.is_dir()) {
        places.clean();
    }
}

/// Fetches `version` and has it wait. Takes as long as the download does.
pub fn fetch(version: Version) -> Result<(), Trouble> {
    let places = Places::new().ok_or_else(|| Trouble::Unfit("no folder for it".into()))?;
    let unfit = |error: io::Error| Trouble::Unfit(error.to_string());
    fs::create_dir_all(&places.0).map_err(unfit)?;
    let (image, disk, coming) = places.half_way();
    places.clean();
    let got = (|| {
        download(version, &image)?;
        fs::create_dir_all(&disk).map_err(unfit)?;
        run(Command::new("/usr/bin/hdiutil")
            .args(["attach", "-quiet", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
            .arg(&disk)
            .arg(&image))
        .map_err(Trouble::Unfit)?;
        run(Command::new("/usr/bin/ditto").arg(disk.join("Loudpaper.app")).arg(&coming)).map_err(Trouble::Unfit)?;
        check(&coming, version).map_err(Trouble::Unfit)?;
        fs::remove_dir_all(places.next()).ok();
        fs::remove_file(places.trying()).ok();
        fs::rename(&coming, places.next()).map_err(unfit)
    })();
    places.clean();
    if let Err(Trouble::Unfit(why)) = &got {
        eprintln!("updates: {version} can't be used: {why}");
        fs::write(places.failed(), version.to_string()).ok();
    }
    got
}

fn download(version: Version, to: &Path) -> Result<(), Trouble> {
    // a made-up place, to try it: in builds for development only
    let other = std::env::var("LOUDPAPER_DOWNLOADS").ok().filter(|_| cfg!(debug_assertions));
    let from = other.as_deref().unwrap_or(DOWNLOADS);
    let done = Command::new("/usr/bin/curl")
        .args(["--fail", "--location", "--silent", "--connect-timeout", "20", "--max-filesize", MOST_BYTES])
        // one that has stopped coming is given up
        .args(["--speed-limit", "1000", "--speed-time", "60"])
        .args(["--proto", if other.is_some() { "=http,https" } else { "=https" }, "--output"])
        .arg(to)
        .arg(format!("{from}/v{version}/Loudpaper-{version}.dmg"))
        .stdin(Stdio::null())
        .status();
    if done.is_ok_and(|status| status.success()) { Ok(()) } else { Err(Trouble::Offline) }
}

/// Whether the app at `path` is Loudpaper `version`, signed with our key, and nothing in it changed since.
fn check(path: &Path, version: Version) -> Result<(), String> {
    let id = plist(&bundle().ok_or("not running from the app")?, "CFBundleIdentifier").ok_or("no name of its own")?;
    is_signed(path, &id)?;
    // read only now: it's part of what's signed, so an old release can't be passed off as a new one
    match version_of(path) {
        Some(found) if found == version && own().is_some_and(|own| found > own) => Ok(()),
        found => Err(format!("it says it's {found:?}")),
    }
}

fn is_signed(path: &Path, id: &str) -> Result<(), String> {
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
        return Err("an odd name".into());
    }
    let ours = format!("-R=identifier \"{id}\" and certificate leaf = H\"{SIGNED_WITH}\"");
    run(Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict", &ours]).arg(path))
}

fn version_of(app: &Path) -> Option<Version> {
    app.is_dir().then(|| Version::parse(&plist(app, "CFBundleShortVersionString")?)).flatten()
}

fn plist(app: &Path, key: &str) -> Option<String> {
    let out = Command::new("/usr/bin/plutil")
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(app.join("Contents/Info.plist"))
        .stdin(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn read_version(file: &Path) -> Option<Version> {
    Version::parse(fs::read_to_string(file).ok()?.trim())
}

/// Forgets the one that's waiting.
pub fn drop_waiting() {
    if let Some(places) = Places::new() {
        fs::remove_dir_all(places.next()).ok();
    }
}

/// The app is about to end: another process puts the waiting version in place once it has. False when there's none, or
/// it can't: then nothing has changed.
pub fn hand_over(then: Then) -> bool {
    let (Some(version), Some(places), Some(app)) = (waiting(), Places::new(), bundle()) else { return false };
    if !can_get(version) {
        return false;
    }
    let started = fs::write(places.trying(), version.to_string()).and_then(|()| {
        Command::new(std::env::current_exe()?)
            .args([PUT_IN_PLACE, &std::process::id().to_string(), then.word()])
            .arg(app)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            // or what ends the app may end it too
            .process_group(0)
            .spawn()
    });
    match started {
        Ok(_) => eprintln!("updates: {version} goes in place now"),
        Err(ref error) => eprintln!("updates: couldn't start putting {version} in place: {error}"),
    }
    started.is_ok()
}

/// The app has started. True if it's to end at once: a new version waits, and goes in place first.
pub fn at_start(quietly: bool) -> bool {
    let Some(places) = Places::new().filter(|places| places.0.is_dir()) else { return false };
    let Some(version) = waiting() else { return false };
    if read_version(&places.trying()) == Some(version) {
        // closed and opened again at once: it's still going in place
        if run(Command::new("/usr/bin/pgrep").args(["-f", "--", &format!("loudpaper {PUT_IN_PLACE} ")])).is_ok() {
            return fs::write(places.wanted(), "").is_ok();
        }
        // it was tried, and this older one is what opened
        eprintln!("updates: {version} wasn't put in place");
        places.give_up(version);
        return false;
    }
    hand_over(if quietly { Then::OpenQuietly } else { Then::Open })
}

/// The app is open and works: what's left of putting it in place can go.
pub fn has_opened() {
    // a bare binary being tried isn't what was put in place
    let Some(places) = bundle().and_then(|_| Places::new()).filter(|places| places.0.is_dir()) else { return };
    fs::write(places.opened(), "").ok();
    thread::spawn(move || {
        if read_version(&places.trying()).is_some_and(|tried| own().is_some_and(|own| own >= tried)) {
            eprintln!("updates: now {}", env!("CARGO_PKG_VERSION"));
            fs::remove_file(places.trying()).ok();
            fs::remove_file(places.failed()).ok();
        }
        if waiting().is_none() {
            fs::remove_dir_all(places.next()).ok();
        }
        // not while the one that put it there may still want it back
        thread::sleep(Duration::from_secs(5));
        fs::remove_dir_all(places.previous()).ok();
        fs::remove_file(places.opened()).ok();
    });
}

/// `--put-in-place PID THEN APP`: the other process.
pub fn put_in_place(mut args: impl Iterator<Item = String>) {
    let closing = args.next().and_then(|pid| pid.parse::<i32>().ok());
    let then = Then::from_word(&args.next().unwrap_or_default());
    let (Some(closing), Some(app), Some(places)) = (closing, args.next().map(PathBuf::from), Places::new()) else {
        return eprintln!("updates: nothing to put in place");
    };
    let since = Instant::now();
    while is_running(closing) {
        if since.elapsed() > CLOSES_WITHIN {
            return eprintln!("updates: Loudpaper didn't close");
        }
        thread::sleep(Duration::from_millis(100));
    }
    fs::remove_file(places.opened()).ok();
    fs::remove_file(places.wanted()).ok();
    let next = places.next();
    let version = version_of(&next);
    // once more: it has waited where any program can write
    let swapped = version
        .ok_or_else(|| "it's gone".to_string())
        .and_then(|version| check(&next, version))
        .and_then(|()| swap(&next, &app).map_err(|error| error.to_string()));
    match &swapped {
        Ok(()) => {
            fs::remove_dir_all(places.previous()).ok();
            fs::rename(&next, places.previous()).ok();
        }
        Err(why) => {
            eprintln!("updates: not put in place: {why}");
            version.into_iter().for_each(|version| places.give_up(version));
        }
    }
    let then = match then {
        Then::Nothing if fs::remove_file(places.wanted()).is_ok() => Then::Open,
        Then::Nothing => return,
        then => then,
    };
    open(&app, then);
    if swapped.is_err() || opens(&places, &app) {
        return;
    }
    eprintln!("updates: the new version doesn't open: the one before is back");
    match swap(&places.previous(), &app) {
        Ok(()) => {
            fs::remove_dir_all(places.previous()).ok();
            version.into_iter().for_each(|version| places.give_up(version));
            open(&app, then);
        }
        Err(error) => eprintln!("updates: couldn't put it back: {error}"),
    }
}

/// Whether the new version says it's open, or at least runs.
fn opens(places: &Places, app: &Path) -> bool {
    let since = Instant::now();
    let program = format!("^{}/Contents/MacOS/loudpaper( {QUIETLY})?$", app.display());
    let runs = || run(Command::new("/usr/bin/pgrep").args(["-f", &program])).is_ok();
    while since.elapsed() < OPENS_WITHIN {
        if places.opened().exists() {
            return true;
        }
        if since.elapsed() > RUNS_WITHIN && !runs() {
            return false;
        }
        thread::sleep(Duration::from_millis(200));
    }
    runs()
}

fn open(app: &Path, then: Then) {
    let mut open = Command::new("/usr/bin/open");
    // a copy being tried has its own folders, which `open` would leave behind
    if cfg!(debug_assertions) {
        for (name, value) in std::env::vars().filter(|(name, _)| name == "HOME" || name.starts_with("LOUDPAPER_")) {
            open.arg("--env").arg(format!("{name}={value}"));
        }
    }
    open.arg(app);
    if then == Then::OpenQuietly {
        open.args(["--args", QUIETLY]);
    }
    // macOS may still be busy with the copy that closed
    for _ in 0..5 {
        match run(&mut open) {
            Ok(()) => return,
            Err(error) => eprintln!("updates: opening it: {error}"),
        }
        thread::sleep(Duration::from_secs(1));
    }
}

/// Runs a program to its end, with what it says when it fails.
fn run(command: &mut Command) -> Result<(), String> {
    let out = command.stdin(Stdio::null()).output().map_err(|error| error.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    // the last line, without the folder it's in, which has the person's name
    let said = said.trim().lines().last().unwrap_or_default().rsplit('/').next().unwrap_or_default().to_string();
    Err(format!("{}: {said}", out.status))
}

/// Exchanges two folders in one step: at no moment is there no app.
fn swap(one: &Path, other: &Path) -> io::Result<()> {
    const RENAME_SWAP: u32 = 2;
    let path = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other);
    let (one, other) = (path(one)?, path(other)?);
    // SAFETY: two paths that end in a nul and outlive the call
    if unsafe { renamex_np(one.as_ptr(), other.as_ptr(), RENAME_SWAP) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn can_write(path: &Path) -> bool {
    const W_OK: i32 = 2;
    // SAFETY: a path that ends in a nul and outlives the call
    std::ffi::CString::new(path.as_os_str().as_bytes()).is_ok_and(|path| unsafe { access(path.as_ptr(), W_OK) } == 0)
}

fn is_running(pid: i32) -> bool {
    // SAFETY: signal 0 sends nothing, and only asks whether it's there
    pid > 0 && unsafe { kill(pid, 0) } == 0
}

unsafe extern "C" {
    fn renamex_np(from: *const std::ffi::c_char, to: *const std::ffi::c_char, flags: u32) -> i32;
    fn access(path: *const std::ffi::c_char, mode: i32) -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("loudpaper-place-{name}-{}", std::process::id()));
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn two_folders_change_places_in_one_step() {
        let folder = folder("swap");
        let (new, old) = (folder.join("Next"), folder.join("Loudpaper.app"));
        for (path, what) in [(&new, "new"), (&old, "old")] {
            fs::create_dir(path).unwrap();
            fs::write(path.join("what"), what).unwrap();
        }
        swap(&new, &old).unwrap();
        assert_eq!(fs::read_to_string(old.join("what")).unwrap(), "new");
        assert_eq!(fs::read_to_string(new.join("what")).unwrap(), "old");
        // with one of them gone, the other stays where it is
        fs::remove_dir_all(&new).unwrap();
        assert!(swap(&new, &old).is_err());
        assert_eq!(fs::read_to_string(old.join("what")).unwrap(), "new");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn only_where_it_can_be_changed() {
        let folder = folder("can");
        let app = folder.join("Loudpaper.app");
        fs::create_dir(&app).unwrap();
        assert!(can_swap(&app, &folder));
        let borrowed = folder.join("AppTranslocation/1/d/Loudpaper.app");
        fs::create_dir_all(&borrowed).unwrap();
        assert!(!can_swap(&borrowed, &folder), "run from where macOS put it");
        assert!(!can_swap(Path::new("/System/Applications/Notes.app"), &folder), "not theirs to change");
        assert!(!can_swap(&folder.join("gone.app"), &folder));
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn an_app_signed_by_someone_else_is_refused() {
        // signed, whole, and Apple's
        assert!(is_signed(Path::new("/System/Applications/Notes.app"), "com.apple.Notes").is_err());
        assert!(is_signed(Path::new("/nowhere"), "app.loudpaper.mac").is_err());
        assert!(is_signed(Path::new("/nowhere"), "x\" or anchor apple or identifier \"y").is_err());
    }

    #[test]
    fn what_comes_after_is_told_in_a_word() {
        for then in [Then::Nothing, Then::Open, Then::OpenQuietly] {
            assert_eq!(Then::from_word(then.word()), then);
        }
        assert_eq!(Then::from_word("?"), Then::Nothing);
    }
}
