// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Puts text into the app in front: onto the clipboard, then the paste keys, then the clipboard back as it was.

use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use std::{
    process::{Command as Program, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use voice_core::{
    router::{Action, Chord, Command, Edit, Key as Spoken},
    session::Delivery,
};

/// Whether the cursor is in a password field (the Mac turns on secure typing for those).
pub fn in_password_field() -> bool {
    system::secure_typing()
}

/// How long the app in front has to say whether the cursor is in a password field, before words are typed there. The
/// first time it's asked can take a while on a slow PC.
const ANSWERS_WITHIN: Duration = Duration::from_millis(2_000);
/// How long the words stay on the clipboard before what was there goes back: as long as the pill offers ⌘V.
const PUT_BACK_AFTER: Duration = Duration::from_millis(voice_core::session::PASTED_MS);
/// And how long once they were seen to arrive, for an app that reads the clipboard slowly.
const SEEN_ARRIVING: Duration = Duration::from_millis(500);

/// Why the last words were only copied: the pill says so, with what to do about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// They weren't: or only as another app had come to the front.
    No,
    /// Loudpaper isn't allowed under Accessibility.
    NotAllowed,
    /// It is, and only this running app hasn't been told.
    UntilRestart,
}

static BLOCKED: Mutex<Blocked> = Mutex::new(Blocked::No);

pub fn blocked() -> Blocked {
    BLOCKED.lock().map_or(Blocked::No, |blocked| *blocked)
}

fn block(why: Blocked) {
    if let Ok(mut blocked) = BLOCKED.lock() {
        *blocked = why;
    }
}

/// Has them turn Loudpaper on under Accessibility, taking an earlier version's switch off the list first, once: after that
/// it's this version's own.
pub fn ask_for_accessibility() {
    static FORGOTTEN: AtomicBool = AtomicBool::new(false);
    if !FORGOTTEN.swap(true, Ordering::Relaxed) {
        forget_earlier_versions();
    }
    ask_to_press_keys();
    if crate::onboarding::is_added_to_a_list() {
        system::ask_to_be_listed();
    }
    crate::onboarding::open_settings(crate::onboarding::ACCESSIBILITY_SETTINGS);
}

/// Pastes, and puts the clipboard back as it was afterwards.
#[derive(Default)]
pub struct Paster {
    put_back: Option<PutBack>,
}

struct PutBack {
    at: Instant,
    saved: system::Saved,
    /// The clipboard's count of changes once the words were on it. Anything newer is someone else's, and stays.
    ours: isize,
}

impl Paster {
    pub fn type_into_front_app(&mut self, text: &str) -> Delivery {
        match system::in_password_field(ANSWERS_WITHIN) {
            Some(true) => return Delivery::Secure,
            Some(false) => {}
            // it could be one: the person pastes the words where they mean to
            None => {
                eprintln!("paste: the app in front didn't say whether it's a password field");
                return self.copy(text);
            }
        }
        // from the first of several quick dictations: the clipboard as the person left it, unless they've copied
        // something since, which is what goes back
        let saved = match self.put_back.take() {
            Some(put_back) if system::clipboard_changes() == put_back.ours => Some(put_back.saved),
            _ => system::save(),
        };
        let Some(ours) = system::put_on_clipboard(text) else {
            // what was there goes back, not an empty clipboard
            if let Some(saved) = saved {
                system::restore(saved);
            }
            return Delivery::Failed;
        };
        // without permission to press keys, the words wait on the clipboard
        if !may_press_keys() {
            eprintln!("paste: no Accessibility permission");
            block(Blocked::NotAllowed);
            return Delivery::Copied;
        }
        match press_paste() {
            Ok(()) => {
                block(Blocked::No);
                self.put_back = saved.map(|saved| PutBack { at: Instant::now() + PUT_BACK_AFTER, saved, ours });
                Delivery::Pasted
            }
            Err(error) => {
                eprintln!("paste: {error}");
                block(if system::may_press_keys() { Blocked::No } else { Blocked::UntilRestart });
                Delivery::Copied
            }
        }
    }

    /// Puts the words on the clipboard only, for the person to paste where they mean to.
    pub fn copy(&mut self, text: &str) -> Delivery {
        self.put_back = None;
        block(Blocked::No);
        if system::put_on_clipboard(text).is_some() { Delivery::Copied } else { Delivery::Failed }
    }

    /// The words were seen where they belong: nobody needs them on the clipboard, so what was there goes back soon.
    pub fn arrived(&mut self) {
        self.until(|at, now| at.min(now + SEEN_ARRIVING));
    }

    /// The pill offering them is being used: they stay this much longer at least.
    pub fn hold(&mut self, longer: Duration) {
        self.until(|at, now| at.max(now + longer));
    }

    fn until(&mut self, change: impl FnOnce(Instant, Instant) -> Instant) {
        if let Some(put_back) = &mut self.put_back {
            put_back.at = change(put_back.at, Instant::now());
        }
    }

    /// Call now and then.
    pub fn tick(&mut self) {
        if self.put_back.as_ref().is_some_and(|put_back| Instant::now() >= put_back.at)
            && let Some(put_back) = self.put_back.take()
            && system::clipboard_changes() == put_back.ours
        {
            system::restore(put_back.saved);
        }
    }
}

/// What a fresh copy of this program is asked, to answer with how it ends: whether macOS lets it press keys.
pub const MAY_I: &str = "--may-press-keys";
/// How often a fresh copy is asked, while the answer is no.
const ASK_AGAIN: Duration = Duration::from_millis(1500);
/// What the last fresh copy said.
static FRESH: AtomicBool = AtomicBool::new(false);
static ASKED: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether macOS lets the app paste and press keys: Accessibility. While it says no, a fresh copy is asked too, in the
/// background: a running app can go on being told no after it was allowed.
pub fn may_press_keys() -> bool {
    if system::may_press_keys() {
        return true;
    }
    let due = ASKED.lock().is_ok_and(|mut asked| {
        let due = asked.is_none_or(|at| at.elapsed() >= ASK_AGAIN);
        if due {
            *asked = Some(Instant::now());
        }
        due
    });
    if due {
        thread::spawn(ask_a_fresh_copy);
    }
    FRESH.load(Ordering::Relaxed)
}

/// Whether this running app itself has been told so: until it is, only a restart lets it paste.
pub fn may_press_keys_here() -> bool {
    system::may_press_keys()
}

/// The same as [`may_press_keys`], waiting for the fresh copy's answer.
pub fn may_press_keys_now() -> bool {
    system::may_press_keys() || ask_a_fresh_copy()
}

/// Only from the app itself, whose permission the copy has: a bare program has none of its own.
fn ask_a_fresh_copy() -> bool {
    let yes = crate::onboarding::bundle().is_some()
        && std::env::current_exe().is_ok_and(|this| {
            let quiet = Stdio::null;
            let asked = Program::new(this).arg(MAY_I).stdin(quiet()).stdout(quiet()).stderr(quiet()).status();
            asked.is_ok_and(|status| status.success())
        });
    if FRESH.swap(yes, Ordering::Relaxed) != yes {
        eprintln!("accessibility: a fresh copy is {}", if yes { "allowed" } else { "not allowed" });
    }
    yes
}

/// In the fresh copy: what macOS says, and nothing else.
pub fn answer_and_end() -> ! {
    std::process::exit(if system::may_press_keys() { 0 } else { 1 })
}

/// Takes an earlier version of this app off the Accessibility list. Its switch can look on there while this one isn't
/// allowed, as macOS holds it to the program it was turned on for. Only this app's own, and only when it isn't allowed.
pub fn forget_earlier_versions() {
    if crate::onboarding::bundle().is_none() || may_press_keys_now() {
        return;
    }
    let Some(id) = system::own_id() else { return };
    for what in ["Accessibility", "PostEvent", "ListenEvent"] {
        let done = Program::new("/usr/bin/tccutil").args(["reset", what, &id]).stdout(Stdio::null()).status();
        if !done.is_ok_and(|status| status.success()) {
            eprintln!("accessibility: {what} of earlier versions wasn't reset");
        }
    }
}

/// Has macOS show its own question about pressing keys in other apps, unless that's already allowed.
pub fn ask_to_press_keys() {
    if !may_press_keys() {
        // only made for the question it puts up; it fails until the permission is there
        let _ = Enigo::new(&Settings { open_prompt_to_get_permissions: true, ..Default::default() });
    }
}

/// What a command comes to on this computer.
#[derive(Debug, PartialEq)]
enum Steps {
    Open(String),
    /// Each chord in turn: the keys held, then the one pressed.
    Keys(Vec<(Vec<Key>, Key)>),
    /// The output volume, in percent.
    SetVolume(u8),
    /// The sound off, or back on.
    Mute(bool),
}

/// Does a spoken command in the app in front. Keys go by their place on the board, so any layout works.
pub fn run(command: &Command) -> Result<(), Box<dyn std::error::Error>> {
    let presses = match steps(command) {
        Steps::Open(app) => {
            let opened = open_app(&app)?;
            return if opened { Ok(()) } else { Err(format!("couldn't open {app}").into()) };
        }
        // no keys, so nothing typed into a password field either
        Steps::SetVolume(level) => return set_volume(level),
        Steps::Mute(muted) => return mute(muted),
        Steps::Keys(presses) if presses.is_empty() => return Ok(()),
        Steps::Keys(presses) => presses,
    };
    if system::secure_typing() {
        return Err("a password field".into());
    }
    let mut keys = Enigo::new(&Settings { open_prompt_to_get_permissions: false, ..Default::default() })?;
    for (held, key) in presses {
        for modifier in &held {
            keys.key(*modifier, Direction::Press)?;
        }
        let pressed = keys.key(key, Direction::Click);
        for modifier in held.iter().rev() {
            keys.key(*modifier, Direction::Release)?;
        }
        pressed?;
    }
    Ok(())
}

/// ⌘ on a Mac, Control elsewhere.
const COMMAND_KEY: Key = if cfg!(target_os = "macos") { Key::Meta } else { Key::Control };

/// What `command` presses, opens or sets. Nothing for meeting notes: the app starts and stops those itself.
fn steps(command: &Command) -> Steps {
    // the word before the cursor: Option+Delete on a Mac, Control+Backspace elsewhere
    let word_key = if cfg!(target_os = "macos") { Key::Alt } else { Key::Control };
    let (a, z, c, v) = (letter('a'), letter('z'), letter('c'), letter('v'));
    let with_command = |c: char| vec![(vec![COMMAND_KEY], letter(c))];
    let alone = |key: Key| vec![(vec![], key)];
    Steps::Keys(match command {
        Command::Open(app) => return Steps::Open(app.clone()),
        Command::Notes { .. } => vec![],
        Command::Send => alone(Key::Return),
        Command::Edit(edit) => match edit {
            // a line break that doesn't send, in chats too
            Edit::NewLine => vec![(vec![Key::Shift], Key::Return)],
            Edit::SelectAll => vec![(vec![COMMAND_KEY], a)],
            Edit::DeleteLastWord => vec![(vec![word_key], Key::Backspace)],
            Edit::StartOver => vec![(vec![COMMAND_KEY], a), (vec![], Key::Backspace)],
            Edit::Undo => vec![(vec![COMMAND_KEY], z)],
            Edit::Redo => vec![(vec![COMMAND_KEY, Key::Shift], z)],
            Edit::Copy => vec![(vec![COMMAND_KEY], c)],
            Edit::Paste => vec![(vec![COMMAND_KEY], v)],
            Edit::PressTab => alone(Key::Tab),
            Edit::PressEscape => alone(Key::Escape),
        },
        Command::Do(action) => match action {
            Action::NewTab => with_command('t'),
            Action::CloseTab => with_command('w'),
            // Safari, Chrome, Firefox and Arc all take Control+Tab
            Action::NextTab => vec![(vec![Key::Control], Key::Tab)],
            Action::PreviousTab => vec![(vec![Key::Control, Key::Shift], Key::Tab)],
            Action::Reload => with_command('r'),
            // these scroll without moving the cursor in a text field
            Action::ScrollDown => alone(Key::PageDown),
            Action::ScrollUp => alone(Key::PageUp),
            Action::ScrollToTop => alone(Key::Home),
            Action::ScrollToBottom => alone(Key::End),
            // the keyboard's own sound and media keys: the Mac shows its volume on screen, and the music app in charge
            // plays
            Action::VolumeUp => alone(Key::VolumeUp),
            Action::VolumeDown => alone(Key::VolumeDown),
            // said one way or the other, not the mute key, which turns it whichever way it isn't
            Action::Mute(muted) => return Steps::Mute(*muted),
            Action::PlayPause => alone(Key::MediaPlayPause),
            Action::NextTrack => alone(Key::MediaNextTrack),
            Action::PreviousTrack => alone(Key::MediaPrevTrack),
            // the whole screen to a file on the Desktop
            #[cfg(target_os = "macos")]
            Action::Screenshot => vec![(vec![Key::Meta, Key::Shift], letter('3'))],
            // TODO(windows): the snipping tool, for now
            #[cfg(not(target_os = "macos"))]
            Action::Screenshot => vec![(vec![Key::Meta, Key::Shift], letter('s'))],
            #[cfg(target_os = "macos")]
            Action::LockScreen => vec![(vec![Key::Control, Key::Meta], letter('q'))],
            #[cfg(not(target_os = "macos"))]
            Action::LockScreen => vec![(vec![Key::Meta], letter('l'))],
            Action::Volume(level) => return Steps::SetVolume(*level),
            Action::Press(chord) => vec![pressed(chord)],
        },
    })
}

/// A chord said by name, as the keys to hold and the one to press.
fn pressed(chord: &Chord) -> (Vec<Key>, Key) {
    let modifiers = [
        (chord.control, Key::Control),
        (chord.option, Key::Alt),
        (chord.shift, Key::Shift),
        (chord.command, COMMAND_KEY),
    ];
    let held = modifiers.into_iter().filter(|(on, _)| *on).map(|(_, key)| key).collect();
    let key = match chord.key {
        Spoken::Char(c) => letter(c),
        Spoken::Return => Key::Return,
        Spoken::Tab => Key::Tab,
        Spoken::Space => Key::Space,
        Spoken::Delete => Key::Backspace,
        Spoken::ForwardDelete => Key::Delete,
        Spoken::Escape => Key::Escape,
        Spoken::Up => Key::UpArrow,
        Spoken::Down => Key::DownArrow,
        Spoken::Left => Key::LeftArrow,
        Spoken::Right => Key::RightArrow,
        Spoken::Home => Key::Home,
        Spoken::End => Key::End,
        Spoken::PageUp => Key::PageUp,
        Spoken::PageDown => Key::PageDown,
        Spoken::F(n) => {
            const F: [Key; 12] = [
                Key::F1,
                Key::F2,
                Key::F3,
                Key::F4,
                Key::F5,
                Key::F6,
                Key::F7,
                Key::F8,
                Key::F9,
                Key::F10,
                Key::F11,
                Key::F12,
            ];
            F[usize::from(n.clamp(1, 12)) - 1]
        }
    };
    (held, key)
}

/// A letter, digit or mark by its place on a US board, so the key is the same whatever layout is on (Bangla layouts
/// have no v). The codes are `kVK_ANSI_…` in HIToolbox's Events.h.
#[cfg(target_os = "macos")]
fn letter(c: char) -> Key {
    let code = match c.to_ascii_lowercase() {
        'a' => 0x00,
        's' => 0x01,
        'd' => 0x02,
        'f' => 0x03,
        'h' => 0x04,
        'g' => 0x05,
        'z' => 0x06,
        'x' => 0x07,
        'c' => 0x08,
        'v' => 0x09,
        'b' => 0x0B,
        'q' => 0x0C,
        'w' => 0x0D,
        'e' => 0x0E,
        'r' => 0x0F,
        'y' => 0x10,
        't' => 0x11,
        '1' => 0x12,
        '2' => 0x13,
        '3' => 0x14,
        '4' => 0x15,
        '6' => 0x16,
        '5' => 0x17,
        '=' => 0x18,
        '9' => 0x19,
        '7' => 0x1A,
        '-' => 0x1B,
        '8' => 0x1C,
        '0' => 0x1D,
        ']' => 0x1E,
        'o' => 0x1F,
        'u' => 0x20,
        '[' => 0x21,
        'i' => 0x22,
        'p' => 0x23,
        'l' => 0x25,
        'j' => 0x26,
        '\'' => 0x27,
        'k' => 0x28,
        ';' => 0x29,
        '\\' => 0x2A,
        ',' => 0x2B,
        '/' => 0x2C,
        'n' => 0x2D,
        'm' => 0x2E,
        '.' => 0x2F,
        '`' => 0x32,
        _ => return Key::Unicode(c),
    };
    Key::Other(code)
}

#[cfg(not(target_os = "macos"))]
fn letter(c: char) -> Key {
    Key::Unicode(c)
}

/// AppleScript's own `set volume`, run in osascript itself: no other app is asked, so no Automation question.
#[cfg(target_os = "macos")]
fn set_volume(level: u8) -> Result<(), Box<dyn std::error::Error>> {
    // asking for a volume means wanting to hear it, so the sound comes back on too
    let level = format!("set volume output volume {}", level.min(100));
    osascript(&["set volume without output muted", &level])
}

/// AppleScript's own `set volume` again, for the sound off or back on.
#[cfg(target_os = "macos")]
fn mute(muted: bool) -> Result<(), Box<dyn std::error::Error>> {
    osascript(&[if muted { "set volume with output muted" } else { "set volume without output muted" }])
}

#[cfg(target_os = "macos")]
fn osascript(lines: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<&str> = lines.iter().flat_map(|line| ["-e", line]).collect();
    let status = std::process::Command::new("/usr/bin/osascript").args(args).status()?;
    if status.success() { Ok(()) } else { Err("couldn't change the sound".into()) }
}

#[cfg(not(target_os = "macos"))]
fn set_volume(_level: u8) -> Result<(), Box<dyn std::error::Error>> {
    // TODO(windows): the audio endpoint's master volume
    Err("setting the volume isn't done here yet".into())
}

#[cfg(not(target_os = "macos"))]
fn mute(_muted: bool) -> Result<(), Box<dyn std::error::Error>> {
    // TODO(windows): the audio endpoint's mute
    Err("muting isn't done here yet".into())
}

#[cfg(target_os = "macos")]
fn open_app(app: &str) -> std::io::Result<bool> {
    Ok(std::process::Command::new("open").args(["-a", app]).status()?.success())
}

#[cfg(not(target_os = "macos"))]
fn open_app(_app: &str) -> std::io::Result<bool> {
    // TODO(windows): start menu shortcuts
    Ok(false)
}

/// The apps "open …" can open: every one in the Applications folders, by the name it shows.
pub fn installed_apps() -> Vec<String> {
    let mut folders = vec![
        std::path::PathBuf::from("/Applications"),
        "/Applications/Utilities".into(),
        "/System/Applications".into(),
        "/System/Applications/Utilities".into(),
    ];
    folders.extend(std::env::home_dir().map(|home| home.join("Applications")));
    let names = folders.iter().filter_map(|folder| std::fs::read_dir(folder).ok()).flatten().flatten();
    let mut apps: Vec<String> =
        names.filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".app").map(String::from)).collect();
    apps.sort();
    apps.dedup();
    apps
}

fn press_paste() -> Result<(), Box<dyn std::error::Error>> {
    let mut keys = Enigo::new(&Settings { open_prompt_to_get_permissions: false, ..Default::default() })?;
    // the key's place on the board, so it works whatever layout is on (Bangla layouts have no v)
    #[cfg(target_os = "macos")]
    let (modifier, v) = (Key::Meta, Key::Other(9));
    #[cfg(not(target_os = "macos"))]
    let (modifier, v) = (Key::Control, Key::V);
    keys.key(modifier, Direction::Press)?;
    let pressed = keys.key(v, Direction::Click);
    keys.key(modifier, Direction::Release)?;
    Ok(pressed?)
}

#[cfg(target_os = "macos")]
mod system {
    use objc2::{rc::Retained, runtime::ProtocolObject};
    use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString};
    use objc2_foundation::{NSArray, NSData, NSString};

    /// Every item on the clipboard, in every form it was offered.
    pub type Saved = Vec<Vec<(Retained<NSString>, Retained<NSData>)>>;

    /// The nspasteboard.org marks: clipboard managers skip transient things, and a password manager's copy must not be
    /// put back where it had already cleared itself.
    const TRANSIENT: &str = "org.nspasteboard.TransientType";
    const AUTOMATIC: &str = "org.nspasteboard.AutoGeneratedType";

    pub fn save() -> Option<Saved> {
        save_from(&NSPasteboard::generalPasteboard())
    }

    fn save_from(clipboard: &NSPasteboard) -> Option<Saved> {
        let items = clipboard.pasteboardItems()?;
        let saved: Saved = items
            .iter()
            .map(|item| item.types().iter().filter_map(|kind| Some((kind.clone(), item.dataForType(&kind)?))).collect())
            .collect();
        let transient = saved.iter().flatten().any(|(kind, _)| kind.to_string() == TRANSIENT);
        (!transient).then_some(saved)
    }

    /// The clipboard's count of changes after, or `None` when it couldn't be written.
    pub fn put_on_clipboard(text: &str) -> Option<isize> {
        put_on(&NSPasteboard::generalPasteboard(), text)
    }

    fn put_on(clipboard: &NSPasteboard, text: &str) -> Option<isize> {
        clipboard.clearContents();
        // SAFETY: a constant AppKit defines
        let written = clipboard.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
        for mark in [TRANSIENT, AUTOMATIC] {
            clipboard.setData_forType(Some(&NSData::new()), &NSString::from_str(mark));
        }
        written.then(|| clipboard.changeCount())
    }

    pub fn clipboard_changes() -> isize {
        NSPasteboard::generalPasteboard().changeCount()
    }

    pub fn restore(saved: Saved) {
        restore_to(&NSPasteboard::generalPasteboard(), saved);
    }

    fn restore_to(clipboard: &NSPasteboard, saved: Saved) {
        clipboard.clearContents();
        if saved.is_empty() {
            return;
        }
        let items: Vec<_> = saved
            .into_iter()
            .map(|forms| {
                let item = NSPasteboardItem::new();
                for (kind, data) in forms {
                    item.setData_forType(&data, &kind);
                }
                ProtocolObject::from_retained(item)
            })
            .collect();
        clipboard.writeObjects(&NSArray::from_retained_slice(&items));
    }

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn IsSecureEventInputEnabled() -> u8;
    }
    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrusted() -> u8;
        fn CGPreflightPostEventAccess() -> bool;
        fn CGRequestPostEventAccess() -> bool;
    }

    pub fn secure_typing() -> bool {
        // SAFETY: takes nothing, returns a Boolean, callable from any thread
        unsafe { IsSecureEventInputEnabled() != 0 }
    }

    /// The Mac knows at once.
    pub fn in_password_field(_within: std::time::Duration) -> Option<bool> {
        Some(secure_typing())
    }

    /// The app's bundle identifier.
    pub fn own_id() -> Option<String> {
        use objc2::{class, msg_send, rc::Retained, runtime::NSObject};
        // SAFETY: the app's own bundle, always there, and its identifier, which a bare program has none of
        let id: Option<Retained<objc2_foundation::NSString>> = unsafe {
            let bundle: Retained<NSObject> = msg_send![class!(NSBundle), mainBundle];
            msg_send![&*bundle, bundleIdentifier]
        };
        id.map(|id| id.to_string())
    }

    /// From macOS 27.3 this shows nothing, but puts the app under "Recently Requested" behind the list's +.
    pub fn ask_to_be_listed() {
        // SAFETY: takes nothing, returns a bool
        unsafe { CGRequestPostEventAccess() };
    }

    /// Accessibility permission. Only looks; never asks.
    pub fn may_press_keys() -> bool {
        // SAFETY: as above
        unsafe { AXIsProcessTrusted() != 0 && CGPreflightPostEventAccess() }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn puts_back_every_form_of_every_item() {
            // a clipboard of its own: the real one is the person's
            let clipboard = NSPasteboard::pasteboardWithUniqueName();
            let (text, picture) = (NSString::from_str("public.utf8-plain-text"), NSString::from_str("public.png"));
            let first = NSPasteboardItem::new();
            first.setData_forType(&NSData::with_bytes(b"copied"), &text);
            first.setData_forType(&NSData::with_bytes(&[137, 80, 78, 71]), &picture);
            let second = NSPasteboardItem::new();
            second.setData_forType(&NSData::with_bytes(b"second"), &text);
            let items = [first, second].map(ProtocolObject::from_retained);
            clipboard.clearContents();
            clipboard.writeObjects(&NSArray::from_retained_slice(&items));

            let before = save_from(&clipboard).expect("something to save");
            let ours = put_on(&clipboard, "dictated words").expect("written");
            assert_eq!(clipboard.changeCount(), ours);
            assert!(save_from(&clipboard).is_none(), "the dictation is marked, so a later save would skip it");
            restore_to(&clipboard, before);
            let after = save_from(&clipboard).expect("put back");
            let bytes = |saved: &Saved, item: usize, kind: &NSString| {
                saved[item].iter().find(|(k, _)| **k == *kind).map(|(_, data)| data.to_vec())
            };
            assert_eq!(after.len(), 2);
            assert_eq!(bytes(&after, 0, &text).as_deref(), Some(&b"copied"[..]));
            assert_eq!(bytes(&after, 0, &picture).as_deref(), Some(&[137, 80, 78, 71][..]));
            assert_eq!(bytes(&after, 1, &text).as_deref(), Some(&b"second"[..]));
            // SAFETY: frees this test clipboard; takes and returns nothing
            let _: () = unsafe { objc2::msg_send![&*clipboard, releaseGlobally] };
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use std::{sync::mpsc, thread, time::Duration};
    use windows::{
        Win32::{
            Foundation::{HANDLE, HGLOBAL},
            System::{
                Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
                DataExchange::{
                    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardSequenceNumber,
                    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
                },
                Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            },
            UI::Accessibility::{CUIAutomation, IUIAutomation},
        },
        core::w,
    };

    /// What was on the clipboard, in every form that's plain memory.
    pub type Saved = Vec<(u32, Vec<u8>)>;

    const CF_UNICODETEXT: u32 = 13;
    /// Forms that aren't memory but something of Windows' own (CF_BITMAP, CF_METAFILEPICT, CF_PALETTE, CF_ENHMETAFILE,
    /// and the ones their owner draws): a picture is there as CF_DIB too.
    const NOT_MEMORY: [u32; 8] = [2, 3, 9, 14, 0x80, 0x82, 0x83, 0x8E];
    /// More than this isn't copied to be put back.
    const MOST: usize = 200_000_000;

    /// The clipboard, open until dropped. Another program may have it for a moment.
    struct Open;

    impl Open {
        fn new() -> Option<Self> {
            for _ in 0..10 {
                // SAFETY: closed again when this is dropped
                if unsafe { OpenClipboard(None) }.is_ok() {
                    return Some(Self);
                }
                thread::sleep(Duration::from_millis(10));
            }
            None
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: it's open
            let _ = unsafe { CloseClipboard() };
        }
    }

    /// The mark password managers put on what no clipboard history may keep, and which must not be put back where they
    /// had already cleared it. Loudpaper puts it on what it pastes.
    fn private() -> u32 {
        // SAFETY: a constant string
        unsafe { RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")) }
    }

    pub fn save() -> Option<Saved> {
        let _open = Open::new()?;
        // SAFETY: the clipboard is open; its memory is only read, while it's locked
        unsafe {
            if IsClipboardFormatAvailable(private()).is_ok() {
                return None;
            }
            let (mut saved, mut total, mut form) = (Saved::new(), 0, 0);
            loop {
                form = EnumClipboardFormats(form);
                if form == 0 {
                    return Some(saved);
                }
                if NOT_MEMORY.contains(&form) || (0x300..0x400).contains(&form) {
                    continue;
                }
                let Ok(handle) = GetClipboardData(form) else { continue };
                let memory = HGLOBAL(handle.0);
                let (at, long) = (GlobalLock(memory), GlobalSize(memory));
                if at.is_null() {
                    continue;
                }
                total += long;
                if total <= MOST {
                    saved.push((form, std::slice::from_raw_parts(at.cast::<u8>(), long).to_vec()));
                }
                let _ = GlobalUnlock(memory);
                if total > MOST {
                    return None;
                }
            }
        }
    }

    /// With the clipboard open and emptied.
    fn put(form: u32, bytes: &[u8]) -> bool {
        // SAFETY: memory of its own, as long as what's written to it; the clipboard owns it once it's taken
        unsafe {
            let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) else { return false };
            let at = GlobalLock(memory);
            if at.is_null() {
                return false;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast::<u8>(), bytes.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(form, Some(HANDLE(memory.0))).is_ok()
        }
    }

    pub fn put_on_clipboard(text: &str) -> Option<isize> {
        let open = Open::new()?;
        // SAFETY: the clipboard is open
        unsafe { EmptyClipboard() }.ok()?;
        // lines end the way Windows ends them
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let written = put(CF_UNICODETEXT, &bytes);
        put(private(), &[0]);
        drop(open);
        // closing it counts as a change too
        written.then(clipboard_changes)
    }

    pub fn clipboard_changes() -> isize {
        // SAFETY: takes nothing
        unsafe { GetClipboardSequenceNumber() as isize }
    }

    pub fn restore(saved: Saved) {
        let Some(_open) = Open::new() else { return };
        // SAFETY: the clipboard is open
        if unsafe { EmptyClipboard() }.is_ok() {
            for (form, bytes) in &saved {
                put(*form, bytes);
            }
        }
    }

    /// The quick look, for when the key goes down. Before words are typed anywhere it's asked again, with more time.
    pub fn secure_typing() -> bool {
        in_password_field(Duration::from_millis(300)).unwrap_or(false)
    }

    /// Whether the cursor is in a password field, as the app in front tells screen readers. Nothing when it doesn't
    /// answer in time. On a thread of its own: asked from a window's own, it could wait for itself.
    pub fn in_password_field(within: Duration) -> Option<bool> {
        let (tell, told) = mpsc::channel();
        thread::spawn(move || {
            // SAFETY: COM is started and ended on this thread, and what's made with it is gone before that
            unsafe {
                if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                    return;
                }
                let password = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                    .and_then(|all| all.GetFocusedElement()?.CurrentIsPassword());
                let _ = tell.send(password.is_ok_and(|password| password.as_bool()));
                CoUninitialize();
            }
        });
        match told.recv_timeout(within) {
            Ok(password) => Some(password),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            // it couldn't be asked at all
            Err(mpsc::RecvTimeoutError::Disconnected) => Some(false),
        }
    }

    pub fn ask_to_be_listed() {}

    /// Windows needs no permission for it.
    pub fn may_press_keys() -> bool {
        true
    }

    pub fn own_id() -> Option<String> {
        None
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn what_was_copied_comes_back_after_a_paste() {
            let copied: Vec<u8> = "copied".encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            restore(vec![(CF_UNICODETEXT, copied.clone())]);
            let before = save().expect("something to save");
            let ours = put_on_clipboard("কথা\ntwo").expect("written");
            assert_eq!(clipboard_changes(), ours);
            assert_eq!(arboard::Clipboard::new().unwrap().get_text().unwrap(), "কথা\r\ntwo");
            assert!(save().is_none(), "the dictation is marked, so a later save would skip it");
            restore(before);
            let after = save().expect("put back");
            let text = after.iter().find(|(form, _)| *form == CF_UNICODETEXT).expect("text");
            assert_eq!(text.1[..copied.len()], copied);
        }
    }
}

// Only what each command comes to: nothing here presses a key, sets the volume or locks the screen.
#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn keys(command: Command) -> Vec<(Vec<Key>, Key)> {
        match steps(&command) {
            Steps::Keys(keys) => keys,
            other => panic!("{command:?} came to {other:?}"),
        }
    }
    fn action(action: Action) -> Vec<(Vec<Key>, Key)> {
        keys(Command::Do(action))
    }
    fn chord(held: &[Key], key: Key) -> Vec<(Vec<Key>, Key)> {
        vec![(held.to_vec(), key)]
    }

    #[test]
    fn tabs_and_pages() {
        assert_eq!(action(Action::NewTab), chord(&[Key::Meta], Key::Other(0x11)), "⌘T");
        assert_eq!(action(Action::CloseTab), chord(&[Key::Meta], Key::Other(0x0D)), "⌘W");
        assert_eq!(action(Action::NextTab), chord(&[Key::Control], Key::Tab), "⌃Tab");
        assert_eq!(action(Action::PreviousTab), chord(&[Key::Control, Key::Shift], Key::Tab), "⌃⇧Tab");
        assert_eq!(action(Action::Reload), chord(&[Key::Meta], Key::Other(0x0F)), "⌘R");
        assert_eq!(action(Action::ScrollDown), chord(&[], Key::PageDown));
        assert_eq!(action(Action::ScrollUp), chord(&[], Key::PageUp));
        assert_eq!(action(Action::ScrollToTop), chord(&[], Key::Home));
        assert_eq!(action(Action::ScrollToBottom), chord(&[], Key::End));
    }

    #[test]
    fn the_screen() {
        assert_eq!(action(Action::Screenshot), chord(&[Key::Meta, Key::Shift], Key::Other(0x14)), "⌘⇧3");
        assert_eq!(action(Action::LockScreen), chord(&[Key::Control, Key::Meta], Key::Other(0x0C)), "⌃⌘Q");
    }

    #[test]
    fn sound_by_the_media_keys_or_set_outright() {
        assert_eq!(action(Action::VolumeUp), chord(&[], Key::VolumeUp));
        assert_eq!(action(Action::VolumeDown), chord(&[], Key::VolumeDown));
        assert_eq!(steps(&Command::Do(Action::Mute(true))), Steps::Mute(true));
        assert_eq!(steps(&Command::Do(Action::Mute(false))), Steps::Mute(false));
        assert_eq!(action(Action::PlayPause), chord(&[], Key::MediaPlayPause));
        assert_eq!(action(Action::NextTrack), chord(&[], Key::MediaNextTrack));
        assert_eq!(action(Action::PreviousTrack), chord(&[], Key::MediaPrevTrack));
        assert_eq!(steps(&Command::Do(Action::Volume(50))), Steps::SetVolume(50));
    }

    #[test]
    fn keys_said_by_name() {
        use voice_core::router::Key as K;
        let said = |command, shift, option, control, key| Action::Press(Chord { command, shift, option, control, key });
        assert_eq!(action(said(true, false, false, false, K::Char('c'))), chord(&[Key::Meta], Key::Other(0x08)));
        assert_eq!(
            action(said(true, true, false, false, K::Char('t'))),
            chord(&[Key::Shift, Key::Meta], Key::Other(0x11)),
            "⌘⇧T"
        );
        assert_eq!(
            action(said(false, false, true, true, K::Delete)),
            chord(&[Key::Control, Key::Alt], Key::Backspace),
            "⌃⌥Delete"
        );
        assert_eq!(action(Action::Press(Chord::key(K::Return))), chord(&[], Key::Return));
        assert_eq!(action(Action::Press(Chord::key(K::ForwardDelete))), chord(&[], Key::Delete));
        assert_eq!(action(Action::Press(Chord::key(K::F(5)))), chord(&[], Key::F5));
        assert_eq!(action(Action::Press(Chord::key(K::Left))), chord(&[], Key::LeftArrow));
        assert_eq!(action(said(true, false, false, false, K::Char(','))), chord(&[Key::Meta], Key::Other(0x2B)));
    }

    #[test]
    fn the_others_as_before() {
        assert_eq!(keys(Command::Send), chord(&[], Key::Return));
        assert_eq!(keys(Command::Edit(Edit::Undo)), chord(&[Key::Meta], Key::Other(0x06)));
        assert_eq!(keys(Command::Edit(Edit::NewLine)), chord(&[Key::Shift], Key::Return));
        assert_eq!(steps(&Command::Open("Slack".into())), Steps::Open("Slack".into()));
        // the app starts and stops them itself
        assert_eq!(keys(Command::Notes { start: true }), []);
    }

    #[test]
    fn every_place_is_its_own() {
        let marks = r"abcdefghijklmnopqrstuvwxyz0123456789-=[]\;',./`";
        let mut places: Vec<Key> = marks.chars().map(letter).collect();
        assert!(places.iter().all(|key| matches!(key, Key::Other(_))));
        places.sort_by_key(|key| format!("{key:?}"));
        places.dedup();
        assert_eq!(places.len(), marks.len());
    }
}

/// On a Windows screen with nothing else going on, one at a time: `cargo test typing_for_real -- --ignored`.
#[cfg(all(test, windows))]
mod typing_for_real {
    use super::*;
    use std::{
        process::{Child, Command},
        thread::sleep,
    };

    const POWERSHELL: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
    const WORDS: &str = "Hello Maya, কাল দেখা হবে, कल मिलते हैं 👋";

    /// A window with one field that has the cursor. What's in it goes to `file` as it changes.
    fn field(password: bool, file: &std::path::Path) -> Child {
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object Windows.Forms.Form; $f.TopMost = $true; \
             $t = New-Object Windows.Forms.TextBox; $t.UseSystemPasswordChar = ${password}; $t.Width = 250; \
             $t.Add_TextChanged({{ [IO.File]::WriteAllText('{}', $t.Text) }}); $f.Controls.Add($t); \
             $f.Add_Shown({{ $f.Activate(); $t.Focus() }}); [void]$f.ShowDialog()",
            file.display()
        );
        let child = Command::new(POWERSHELL).args(["-NoProfile", "-STA", "-Command", &script]).spawn().unwrap();
        sleep(Duration::from_secs(8));
        child
    }

    #[test]
    #[ignore = "types into a window of its own"]
    fn words_arrive_and_the_clipboard_comes_back() {
        let file = std::env::temp_dir().join("loudpaper-typed.txt");
        let _ = std::fs::remove_file(&file);
        // as a person copies: what Loudpaper itself puts there is marked, and isn't kept
        let copy = ["-NoProfile", "-Command", "Set-Clipboard 'copied before'"];
        assert!(Command::new(POWERSHELL).args(copy).status().unwrap().success());
        let mut window = field(false, &file);
        let mut paster = Paster::default();
        let delivery = paster.type_into_front_app(WORDS);
        sleep(Duration::from_secs(1));
        paster.arrived();
        sleep(SEEN_ARRIVING + Duration::from_millis(200));
        paster.tick();
        let typed = std::fs::read_to_string(&file);
        let _ = window.kill();
        let clipboard = Command::new(POWERSHELL).args(["-NoProfile", "-Command", "Get-Clipboard"]).output().unwrap();
        assert_eq!(delivery, Delivery::Pasted);
        assert_eq!(typed.unwrap(), WORDS);
        assert_eq!(String::from_utf8_lossy(&clipboard.stdout).trim(), "copied before");
    }

    #[test]
    #[ignore = "opens a window of its own"]
    fn a_password_field_gets_nothing() {
        let file = std::env::temp_dir().join("loudpaper-secret.txt");
        let _ = std::fs::remove_file(&file);
        let mut window = field(true, &file);
        let asked = Instant::now();
        let delivery = Paster::default().type_into_front_app(WORDS);
        println!("asked in {} ms", asked.elapsed().as_millis());
        sleep(Duration::from_secs(1));
        let _ = window.kill();
        assert_eq!(delivery, Delivery::Secure);
        assert!(!file.exists(), "something was typed there");
    }
}
