// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Watches the text box a dictation was pasted into, for a minute, to learn from words the person corrects there.
//!
//! What's in the box is compared in memory and dropped. Only a corrected word is kept, on their own list. Password fields
//! are never read.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};
use voice_core::fixes::{Fix, Watch};

/// How often to look. [`Watch`] counts looks, so this also sets how long a correction must stay.
const LOOK: Duration = Duration::from_millis(500);
const WATCH_FOR: Duration = Duration::from_secs(60);
/// How often while the pasted words haven't shown up yet: the pill waits to hear.
const LOOK_FIRST: Duration = Duration::from_millis(150);
/// For how long it looks that often.
const FIRST: Duration = Duration::from_millis(900);
/// How long the pasted words may take to show up in the box.
const ARRIVES_WITHIN: Duration = Duration::from_secs(3);

pub struct Watcher {
    /// Counts dictations: a thread stops when its own is no longer the last.
    latest: Arc<AtomicU64>,
    found: Sender<Fix>,
    fixes: Receiver<Fix>,
    /// Which dictation was seen in the box.
    seen: Sender<u64>,
    arrived: Receiver<u64>,
}

impl Watcher {
    pub fn new() -> Self {
        let (found, fixes) = channel();
        let (seen, arrived) = channel();
        Self { latest: Arc::default(), found, fixes, seen, arrived }
    }

    /// Call on the main thread, right after pasting.
    pub fn watch(&self, pasted: &str) {
        let mine = self.latest.fetch_add(1, Ordering::Relaxed) + 1;
        let Some((app, name)) = system::front_app() else { return };
        let (latest, found, pasted) = (self.latest.clone(), self.found.clone(), pasted.to_string());
        let seen = self.seen.clone();
        // another app can take its time to answer, so the screen never waits for it
        thread::spawn(move || {
            let is_latest = || latest.load(Ordering::Relaxed) == mine;
            let arrived = || {
                let _ = seen.send(mine);
            };
            for fix in follow(app, &name, &pasted, is_latest, arrived, |fix| drop(found.send(fix))) {
                let _ = found.send(fix);
            }
        });
    }

    pub fn fixes(&self) -> Vec<Fix> {
        self.fixes.try_iter().collect()
    }

    /// Whether the last words pasted have just been seen in the box.
    pub fn arrived(&self) -> bool {
        let latest = self.latest.load(Ordering::Relaxed);
        self.arrived.try_iter().any(|dictation| dictation == latest)
    }
}

/// Hands over corrections as they settle, and returns the ones left when the watch ends.
fn follow(
    app: i32,
    name: &str,
    pasted: &str,
    is_latest: impl Fn() -> bool,
    arrived: impl Fn(),
    found: impl Fn(Fix),
) -> Vec<Fix> {
    let started = Instant::now();
    let (text_box, mut watch) = loop {
        thread::sleep(if started.elapsed() < FIRST { LOOK_FIRST } else { LOOK });
        if !is_latest() {
            return Vec::new();
        }
        let text_box = system::focused_box(app);
        let text = text_box.as_ref().and_then(system::TextBox::text);
        if let (Some(text_box), Some(text)) = (text_box, &text)
            && let Some(watch) = Watch::new(text, pasted)
        {
            arrived();
            break (text_box, watch);
        }
        if started.elapsed() > ARRIVES_WITHIN {
            // says nothing about what's in the box
            let why = if text.is_some() { "pasted words not found" } else { "can't read this text box" };
            eprintln!("fixes: {why} in {name}");
            return Vec::new();
        }
    };
    eprintln!("fixes: watching in {name}");
    while is_latest() && started.elapsed() < WATCH_FOR {
        match text_box.text().and_then(|text| watch.look(&text)) {
            Some(settled) => settled.into_iter().for_each(&found),
            None => break,
        }
        thread::sleep(LOOK);
    }
    watch.finish()
}

/// The name of the app in front, as macOS shows it.
/// Which app is in front, by its process.
pub fn front_app_id() -> Option<i32> {
    system::front_app().map(|(id, _)| id)
}

pub fn front_app_name() -> Option<String> {
    system::front_app().map(|(_, name)| name)
}

/// Up to two characters before the cursor in the app in front, and the one after it (`None` at the end of the box);
/// `None` when the app doesn't say.
pub fn around_cursor() -> Option<(String, Option<char>)> {
    let (app, _) = system::front_app()?;
    system::focused_box(app)?.around_cursor()
}

/// The apps open now, by name, A to Z.
pub fn open_apps() -> Vec<String> {
    system::open_apps()
}

#[cfg(target_os = "macos")]
mod system {
    use core_foundation::{
        base::{CFRange, CFType, CFTypeRef, TCFType},
        boolean::CFBoolean,
        string::{CFString, CFStringGetCharacters, CFStringRef},
    };
    use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};
    use std::ptr::null;

    /// A longer text is a document or a terminal's whole history: too slow to read twice a second.
    const LONGEST: usize = 50_000;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
        fn AXUIElementCopyAttributeValue(element: CFTypeRef, attribute: CFStringRef, value: *mut CFTypeRef) -> i32;
        fn AXUIElementSetAttributeValue(element: CFTypeRef, attribute: CFStringRef, value: CFTypeRef) -> i32;
        fn AXUIElementSetMessagingTimeout(element: CFTypeRef, seconds: f32) -> i32;
        fn AXUIElementCopyParameterizedAttributeValue(
            element: CFTypeRef,
            attribute: CFStringRef,
            parameter: CFTypeRef,
            value: *mut CFTypeRef,
        ) -> i32;
        fn AXValueCreate(kind: u32, value: *const std::ffi::c_void) -> CFTypeRef;
        fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut std::ffi::c_void) -> bool;
    }

    /// kAXValueCFRangeType
    const RANGE: u32 = 4;

    #[repr(C)]
    #[derive(Default)]
    struct Range {
        location: isize,
        length: isize,
    }

    pub struct TextBox(CFType);

    /// Its process and name.
    pub fn front_app() -> Option<(i32, String)> {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let name = app.localizedName().map_or_else(|| "an app".to_string(), |name| name.to_string());
        Some((app.processIdentifier(), name))
    }

    /// The names of the apps open now that have a window and a Dock icon, A to Z, this one left out.
    pub fn open_apps() -> Vec<String> {
        let mut names: Vec<String> = NSWorkspace::sharedWorkspace()
            .runningApplications()
            .iter()
            .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
            .filter_map(|app| app.localizedName().map(|name| name.to_string()))
            .filter(|name| name != "Loudpaper")
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup();
        names
    }

    fn attribute(element: &CFType, name: &str) -> Option<CFType> {
        let mut value = null();
        // SAFETY: an element, a string and a place for the answer, which is ours to release when the call succeeds
        let error = unsafe {
            AXUIElementCopyAttributeValue(element.as_CFTypeRef(), CFString::new(name).as_concrete_TypeRef(), &mut value)
        };
        // SAFETY: as above
        (error == 0 && !value.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(value) })
    }

    /// Where the cursor is in this app, unless it's a password field.
    pub fn focused_box(app: i32) -> Option<TextBox> {
        // SAFETY: gives a new element for any number, ours to release
        let app = unsafe { AXUIElementCreateApplication(app) };
        if app.is_null() {
            return None;
        }
        // SAFETY: not null, and ours
        let app = unsafe { CFType::wrap_under_create_rule(app) };
        // SAFETY: a valid element
        unsafe { AXUIElementSetMessagingTimeout(app.as_CFTypeRef(), 1.0) };
        let Some(focused) = attribute(&app, "AXFocusedUIElement") else {
            // Electron apps (Slack, VS Code, Claude) only describe their windows once asked to. Others ignore this.
            // SAFETY: an element, a string and a boolean, all alive during the call
            unsafe {
                AXUIElementSetAttributeValue(
                    app.as_CFTypeRef(),
                    CFString::new("AXManualAccessibility").as_concrete_TypeRef(),
                    CFBoolean::true_value().as_CFTypeRef(),
                );
            }
            return None;
        };
        let kind = attribute(&focused, "AXSubrole").and_then(|kind| kind.downcast::<CFString>());
        if kind.is_some_and(|kind| kind == "AXSecureTextField") {
            return None;
        }
        // SAFETY: a valid element
        unsafe { AXUIElementSetMessagingTimeout(focused.as_CFTypeRef(), 1.0) };
        Some(TextBox(focused))
    }

    impl TextBox {
        pub fn text(&self) -> Option<String> {
            let text = attribute(&self.0, "AXValue")?.downcast::<CFString>()?;
            (text.char_len() as usize <= LONGEST).then(|| text.to_string())
        }

        /// The text from `location`, `length` UTF-16 units of it, as the app gives it.
        fn slice(&self, location: isize, length: isize) -> Option<String> {
            let range = Range { location, length };
            // SAFETY: a CFRange copied into a new AXValue, ours to release
            let range = unsafe { AXValueCreate(RANGE, (&raw const range).cast()) };
            if range.is_null() {
                return None;
            }
            // SAFETY: not null, and ours
            let range = unsafe { CFType::wrap_under_create_rule(range) };
            let mut value = null();
            // SAFETY: an element, a string, a range and a place for the answer, ours when the call succeeds
            let error = unsafe {
                AXUIElementCopyParameterizedAttributeValue(
                    self.0.as_CFTypeRef(),
                    CFString::new("AXStringForRange").as_concrete_TypeRef(),
                    range.as_CFTypeRef(),
                    &mut value,
                )
            };
            if error == 0 && !value.is_null() {
                // SAFETY: as above
                let text = unsafe { CFType::wrap_under_create_rule(value) }.downcast::<CFString>()?;
                // not with `to_string`, which panics at half an emoji
                let mut units = vec![0_u16; usize::try_from(text.char_len()).ok()?];
                let all = CFRange { location: 0, length: text.char_len() };
                // SAFETY: a string, its whole range, and room for as many units as it has
                unsafe { CFStringGetCharacters(text.as_concrete_TypeRef(), all, units.as_mut_ptr()) };
                return Some(decoded(&units));
            }
            // the whole text instead, where it's short enough; the range counts UTF-16 units
            let text: Vec<u16> = self.text()?.encode_utf16().collect();
            let from = usize::try_from(location).ok()?.min(text.len());
            let to = usize::try_from(location + length).ok()?.min(text.len());
            Some(decoded(&text[from..to]))
        }

        pub fn around_cursor(&self) -> Option<(String, Option<char>)> {
            let selected = attribute(&self.0, "AXSelectedTextRange")?;
            let mut at = Range::default();
            // SAFETY: an AXValue, asked for the CFRange it holds, into a struct laid out as one
            if !unsafe { AXValueGetValue(selected.as_CFTypeRef(), RANGE, (&raw mut at).cast()) } {
                return None;
            }
            let back = at.location.clamp(0, 2);
            let before = if back == 0 { String::new() } else { self.slice(at.location - back, back)? };
            // what's selected is typed over: the one after it
            let after = self.slice(at.location + at.length.max(0), 1).and_then(|s| s.chars().next());
            Some((before, after))
        }
    }

    /// A piece of a text in UTF-16, which may start or end halfway in an emoji: half of one reads as a space.
    pub fn decoded(units: &[u16]) -> String {
        char::decode_utf16(units.iter().copied()).map(|c| c.unwrap_or(' ')).collect()
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    // TODO(windows): UI Automation has the same two things
    pub struct TextBox;

    pub fn front_app() -> Option<(i32, String)> {
        None
    }

    pub fn open_apps() -> Vec<String> {
        Vec::new()
    }

    pub fn focused_box(_app: i32) -> Option<TextBox> {
        None
    }

    impl TextBox {
        pub fn text(&self) -> Option<String> {
            None
        }

        pub fn around_cursor(&self) -> Option<(String, Option<char>)> {
            None
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::system::decoded;

    #[test]
    fn half_an_emoji_reads_as_a_space() {
        // "😀 " with the cursor after it: the two units before are half the emoji and the space
        assert_eq!(decoded(&[0xDE00, 0x20]), "  ");
        assert_eq!(decoded(&[0xD83D]), " ", "its first half, after the cursor");
        for whole in ["😀", "a😀", "গেল।", "है", ""] {
            assert_eq!(decoded(&whole.encode_utf16().collect::<Vec<_>>()), whole);
        }
    }
}
