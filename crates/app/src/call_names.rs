// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

//! Reads who is on a call and who is talking from the call app's own window, while notes are taken: Google Meet in a
//! browser, and Slack huddles. macOS lets Loudpaper read windows with the Accessibility permission it has for pasting.
//! Only the tiles are kept, only while the meeting goes on, and no name is ever logged.

// How Chromium is asked for its page, and reading on a budget, follow Yogurt (app/native/yogurt-mac/main.swift).
// Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};
use voice_core::{
    Millis,
    calls::CallApp,
    names::{CallReader, Look, Page},
};

/// Looks this often, 0.5 s, and rests at least four times as long as a look took.
const EVERY: Duration = Duration::from_millis(500);

/// Another tab over Meet for this long, 30 s, is worth telling: names carry over a shorter look elsewhere.
const COVERED_AFTER: Duration = Duration::from_secs(30);

/// Looks until dropped.
pub struct CallNames {
    app: CallApp,
    looks: Receiver<Look>,
    stop: Arc<AtomicBool>,
    covered: Arc<AtomicBool>,
}

/// Why no page with a call was read, for the log, and to tell the person when they can do something about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unseen {
    /// The app has no window that may hold a call.
    NoWindow,
    /// Meet is in a tab, with another tab over it.
    Covered,
    /// The window is there, and no page in it.
    NoPage,
    /// More in the page than is read, deeper than is read, or slower than is waited for.
    TooMuch,
    TooDeep,
    TooSlow,
}

impl Unseen {
    fn why(self) -> &'static str {
        match self {
            Self::NoWindow => "no window with it",
            Self::Covered => "another tab is over it",
            Self::NoPage => "its window has no page",
            Self::TooMuch => "its page has too much in it",
            Self::TooDeep => "its page goes too deep",
            Self::TooSlow => "its page took too long",
        }
    }
}

impl CallNames {
    /// For an app whose window it can read. `now` is the meeting's time, which its looks go by.
    pub fn start(app: CallApp, now: Millis) -> Option<Self> {
        let page = match app {
            CallApp::Slack => Page::Slack,
            CallApp::Chrome | CallApp::Arc => Page::Meet,
            // TODO: WhatsApp's and Safari's windows haven't been looked at yet
            CallApp::WhatsApp | CallApp::Safari => return None,
        };
        let (send, looks) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let covered = Arc::new(AtomicBool::new(false));
        let (stopped, is_covered) = (stop.clone(), covered.clone());
        let from = Instant::now();
        // the answers come from another process, and a busy one may take its time: never on the app's own thread
        thread::spawn(move || {
            let mut windows = system::Windows::new(app, page);
            let mut reader = CallReader::new(page, system::my_name());
            let (mut seen, mut looked, mut marked, mut slowest) = (None, 0, 0, Duration::ZERO);
            let (mut said, mut covered_from) = (None, None);
            // how the tiles looked, counted, when last logged: never a name
            let mut shape = None;
            while !stopped.load(Ordering::Relaxed) {
                let at = now + from.elapsed().as_millis() as Millis;
                let began = Instant::now();
                let read = windows.read();
                let found: Vec<Look> = read.iter().filter_map(|window| reader.read(at, window)).collect();
                let took = began.elapsed();
                // of the one window with a call in it; logged when anything but who's talking changes
                if let [window] = read.iter().filter(|window| reader.counts(window).tiles > 0).collect::<Vec<_>>()[..] {
                    let mut counts = reader.counts(window);
                    counts.others = found.first().map_or(0, |look| look.others.len());
                    let key = voice_core::names::Counts { talking: 0, ..counts };
                    if shape != Some(key) {
                        eprintln!("names: {counts}");
                        shape = Some(key);
                    }
                }
                // two windows with a call in them: no telling which one is heard
                let look = if found.len() == 1 { found.into_iter().next() } else { None };
                let others = look.as_ref().map(|look| look.others.len());
                let unseen = if look.is_some() { None } else { windows.unseen() };
                covered_from = (unseen == Some(Unseen::Covered)).then(|| covered_from.unwrap_or(began));
                is_covered.store(covered_from.is_some_and(|from| from.elapsed() >= COVERED_AFTER), Ordering::Relaxed);
                if others != seen || unseen != said {
                    match others {
                        Some(n) => eprintln!("names: {n} others in the call, read in {} ms", took.as_millis()),
                        None => eprintln!(
                            "names: the call can't be seen: {}",
                            unseen.map_or("no one call in the pages read", Unseen::why)
                        ),
                    }
                    (seen, said) = (others, unseen);
                }
                if let Some(look) = look {
                    looked += 1;
                    marked += usize::from(look.talking.is_some());
                    slowest = slowest.max(took);
                    if send.send(look).is_err() {
                        break;
                    }
                }
                thread::sleep(EVERY.max(took * 4));
            }
            eprintln!(
                "names: saw the call {looked} times, {marked} with someone talking, {} ms at the slowest",
                slowest.as_millis()
            );
        });
        Some(Self { app, looks, stop, covered })
    }

    pub fn app(&self) -> CallApp {
        self.app
    }

    /// Meet is in a tab with another over it, where nobody's name can be read.
    pub fn is_covered(&self) -> bool {
        self.covered.load(Ordering::Relaxed)
    }

    /// The looks since the last call, oldest first.
    pub fn looks(&self) -> Vec<Look> {
        self.looks.try_iter().collect()
    }
}

impl Drop for CallNames {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::Unseen;
    use core_foundation::{
        array::{CFArray, CFArrayRef},
        base::{CFType, CFTypeRef, TCFType},
        boolean::CFBoolean,
        string::{CFString, CFStringRef},
    };
    use objc2_app_kit::NSWorkspace;
    use std::{
        ptr::null,
        time::{Duration, Instant},
    };
    use voice_core::{
        calls::CallApp,
        names::{Node, Page},
    };

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
        fn AXUIElementSetMessagingTimeout(element: CFTypeRef, seconds: f32) -> i32;
        fn AXUIElementSetAttributeValue(element: CFTypeRef, attribute: CFStringRef, value: CFTypeRef) -> i32;
        fn AXUIElementCopyMultipleAttributeValues(
            element: CFTypeRef,
            attributes: CFArrayRef,
            options: u32,
            values: *mut CFArrayRef,
        ) -> i32;
    }

    /// A page is read within this many elements, this deep, in this long, or not at all: half a call may be missing the
    /// one who talks.
    const MOST: usize = 8_000;
    const DEEPEST: usize = 70;
    const LONGEST: Duration = Duration::from_millis(1_500);
    /// Of one window's own parts around its page: toolbars and tabs.
    const MOST_AROUND: usize = 400;
    const MOST_WINDOWS: usize = 12;
    const LOOK_AT_TABS_EVERY: Duration = Duration::from_secs(5);

    /// A tab with a call in it: "Meet - abc-defg-hij", or with the event's name after a longer dash.
    fn is_meet_call(title: &str) -> bool {
        title.strip_prefix("Meet").is_some_and(|rest| rest.starts_with(" - ") || rest.starts_with(" – "))
    }

    pub fn my_name() -> Option<String> {
        Some(objc2_foundation::NSFullUserName().to_string())
    }

    /// The values of several attributes at once, in order; `None` for those it lacks.
    fn attributes(element: &CFType, names: &CFArray<CFString>) -> Vec<Option<CFType>> {
        let mut values = null();
        // SAFETY: an element, an array of strings and a place for the answer, ours to release when the call succeeds
        let error = unsafe {
            AXUIElementCopyMultipleAttributeValues(element.as_CFTypeRef(), names.as_concrete_TypeRef(), 0, &mut values)
        };
        if error != 0 || values.is_null() {
            return vec![None; names.len() as usize];
        }
        // SAFETY: as above; its items are CF objects the array holds, retained here for as long as they're used. One
        // it lacks is an AXValue saying so, which is none of the types asked for later.
        let values: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(values) };
        (0..names.len()).map(|n| values.get(n).map(|value| value.clone())).collect()
    }

    fn text(value: &Option<CFType>) -> Option<String> {
        let text = value.as_ref()?.downcast::<CFString>()?.to_string();
        (!text.is_empty()).then_some(text)
    }

    fn list(value: &Option<CFType>) -> Vec<CFType> {
        let Some(array) = value.as_ref().and_then(|value| value.downcast::<CFArray>()) else { return Vec::new() };
        // SAFETY: what the array holds are CF objects, retained here
        array.iter().map(|item| unsafe { CFType::wrap_under_get_rule(*item) }).collect()
    }

    fn names(of: &[&'static str]) -> CFArray<CFString> {
        CFArray::from_CFTypes(&of.iter().map(|name| CFString::from_static_string(name)).collect::<Vec<_>>())
    }

    /// Chrome says it can't, and does it all the same: so what it answers is no use.
    fn set(element: &CFType, name: &'static str, on: bool) {
        // SAFETY: an element, a string and a boolean, all alive during the call
        unsafe {
            AXUIElementSetAttributeValue(
                element.as_CFTypeRef(),
                CFString::from_static_string(name).as_concrete_TypeRef(),
                CFBoolean::from(on).as_CFTypeRef(),
            );
        }
    }

    const FULL: &str = "AXEnhancedUserInterface";

    fn is_full(app: &CFType) -> bool {
        let on = attributes(app, &names(&[FULL]))[0].as_ref().and_then(|on| on.downcast::<CFBoolean>());
        on == Some(CFBoolean::true_value())
    }

    /// A call app's windows.
    pub struct Windows {
        page: Page,
        bundle: CallApp,
        app: Option<(i32, CFType)>,
        asked: bool,
        /// Its pages were turned on here, to turn off again.
        turned_on: bool,
        /// Why the last look saw no page, and until when that Meet is behind another tab is taken as still so.
        unseen: Option<Unseen>,
        covered: Option<(Instant, bool)>,
        window: CFArray<CFString>,
        element: CFArray<CFString>,
        /// Only this process, for a test with a browser of its own.
        #[cfg(test)]
        only: Option<i32>,
    }

    impl Windows {
        pub fn new(bundle: CallApp, page: Page) -> Self {
            Self {
                page,
                bundle,
                app: None,
                asked: false,
                turned_on: false,
                unseen: None,
                covered: None,
                window: names(&["AXRole", "AXTitle", "AXChildren"]),
                element: names(&[
                    "AXRole",
                    "AXTitle",
                    "AXDescription",
                    "AXValue",
                    "AXDOMClassList",
                    "AXDOMIdentifier",
                    "AXChildren",
                ]),
                #[cfg(test)]
                only: None,
            }
        }

        /// The app itself, not a helper of it.
        fn find(&mut self) -> Option<CFType> {
            let running = NSWorkspace::sharedWorkspace().runningApplications();
            let pid = running
                .iter()
                .filter(|app| self.may_read(app.processIdentifier()))
                .filter(|app| app.activationPolicy() == objc2_app_kit::NSApplicationActivationPolicy::Regular)
                .find(|app| app.bundleIdentifier().is_some_and(|id| CallApp::of(&id.to_string()) == Some(self.bundle)))?
                .processIdentifier();
            if let Some((known, app)) = &self.app
                && *known == pid
            {
                return Some(app.clone());
            }
            // SAFETY: gives a new element for any number, ours to release
            let app = unsafe { AXUIElementCreateApplication(pid) };
            if app.is_null() {
                return None;
            }
            // SAFETY: not null, and ours
            let app = unsafe { CFType::wrap_under_create_rule(app) };
            // SAFETY: a valid element
            unsafe { AXUIElementSetMessagingTimeout(app.as_CFTypeRef(), 0.5) };
            (self.asked, self.turned_on) = (false, false);
            self.app = Some((pid, app.clone()));
            Some(app)
        }

        #[cfg(not(test))]
        fn may_read(&self, _: i32) -> bool {
            true
        }

        #[cfg(test)]
        fn may_read(&self, pid: i32) -> bool {
            self.only.is_none_or(|only| only == pid)
        }

        /// The pages that may hold a call, each read whole.
        pub fn read(&mut self) -> Vec<Node> {
            objc2::rc::autoreleasepool(|_| self.read_once())
        }

        /// Why the last look saw no page; `None` when it saw one.
        pub fn unseen(&self) -> Option<Unseen> {
            self.unseen
        }

        /// Whether a browser's tabs have Meet among them, behind another. Looked at every 5 s: a window has many parts.
        fn is_covered(&mut self, windows: &[CFType]) -> bool {
            if let Some((until, covered)) = self.covered
                && Instant::now() < until
            {
                return covered;
            }
            let covered = windows.iter().any(|window| self.has_meet_tab(window));
            self.covered = Some((Instant::now() + LOOK_AT_TABS_EVERY, covered));
            covered
        }

        fn has_meet_tab(&self, window: &CFType) -> bool {
            let tab = names(&["AXRole", "AXTitle", "AXChildren", "AXDescription"]);
            let mut queue = std::collections::VecDeque::from([window.clone()]);
            for _ in 0..MOST_AROUND {
                let Some(element) = queue.pop_front() else { return false };
                let values = attributes(&element, &tab);
                match text(&values[0]).as_deref() {
                    // the pages themselves aren't looked into
                    Some("AXWebArea") => {}
                    Some("AXRadioButton") => {
                        if [&values[1], &values[3]].into_iter().filter_map(text).any(|title| is_meet_call(&title)) {
                            return true;
                        }
                    }
                    _ => queue.extend(list(&values[2])),
                }
            }
            false
        }

        fn read_once(&mut self) -> Vec<Node> {
            self.unseen = Some(Unseen::NoWindow);
            let Some(app) = self.find() else { return Vec::new() };
            let windows = list(&attributes(&app, &names(&["AXWindows"]))[0]);
            let until = Instant::now() + LONGEST;
            let mut pages = Vec::new();
            for window in windows.iter().take(MOST_WINDOWS) {
                // a browser's other windows aren't looked into: Meet's name is in its tab's title, and in its small
                // window over other apps
                let title = text(&attributes(window, &self.window)[1]).unwrap_or_default();
                if self.page == Page::Meet && !title.split(|c: char| !c.is_alphanumeric()).any(|word| word == "Meet") {
                    continue;
                }
                self.ask(&app);
                let Some(page) = self.page_in(window) else {
                    self.unseen = Some(Unseen::NoPage);
                    continue;
                };
                let mut left = MOST;
                match self.copy(&page, 0, &mut left, until) {
                    Ok(node) => pages.push(node),
                    Err(why) => self.unseen = Some(why),
                }
            }
            if !pages.is_empty() {
                self.unseen = None;
            } else if self.page == Page::Meet && self.unseen == Some(Unseen::NoWindow) && self.is_covered(&windows) {
                self.unseen = Some(Unseen::Covered);
            }
            pages
        }

        /// Chromium describes its pages only once asked to: Slack the Electron way, a browser the way screen readers ask.
        /// A browser keeps that off again after the call, unless something else had it on.
        fn ask(&mut self, app: &CFType) {
            if std::mem::replace(&mut self.asked, true) {
                return;
            }
            if self.page == Page::Slack {
                set(app, "AXManualAccessibility", true);
                return;
            }
            if !is_full(app) {
                set(app, FULL, true);
                self.turned_on = true;
            }
        }

        /// The page in a window, found among its toolbars and tabs.
        fn page_in(&self, window: &CFType) -> Option<CFType> {
            let mut queue = std::collections::VecDeque::from([window.clone()]);
            for _ in 0..MOST_AROUND {
                let element = queue.pop_front()?;
                let values = attributes(&element, &self.window);
                if text(&values[0]).as_deref() == Some("AXWebArea") {
                    return Some(element);
                }
                queue.extend(list(&values[2]));
            }
            None
        }

        fn copy(&self, element: &CFType, depth: usize, left: &mut usize, until: Instant) -> Result<Node, Unseen> {
            if *left == 0 {
                return Err(Unseen::TooMuch);
            }
            if depth > DEEPEST {
                return Err(Unseen::TooDeep);
            }
            if Instant::now() > until {
                return Err(Unseen::TooSlow);
            }
            *left -= 1;
            let values = attributes(element, &self.element);
            let plain = text(&values[0]).as_deref() == Some("AXStaticText");
            Ok(Node {
                classes: list(&values[4])
                    .iter()
                    .filter_map(|class| Some(class.downcast::<CFString>()?.to_string()))
                    .collect(),
                id: text(&values[5]),
                label: text(&values[1]).or_else(|| text(&values[2])),
                // what someone is typing is never copied
                text: if plain { text(&values[3]) } else { None },
                children: list(&values[6])
                    .iter()
                    .map(|child| self.copy(child, depth + 1, left, until))
                    .collect::<Result<_, _>>()?,
            })
        }
    }

    impl Drop for Windows {
        fn drop(&mut self) {
            if let Some((_, app)) = self.app.as_ref().filter(|_| self.turned_on) {
                set(app, FULL, false);
            }
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        use voice_core::names::CallReader;

        #[test]
        fn knows_a_tab_with_a_meet_call() {
            assert!(is_meet_call("Meet - abc-defg-hij") && is_meet_call("Meet – Weekly review"));
            assert!(!is_meet_call("Meet the team") && !is_meet_call("Google Meet") && !is_meet_call("Meeting - notes"));
        }

        /// How long Slack's own windows take to read, huddle or not: only counts are said.
        #[test]
        #[ignore = "needs Slack open and the Accessibility permission"]
        fn times_slack() {
            let mut windows = Windows::new(CallApp::Slack, Page::Slack);
            for _ in 0..8 {
                let began = Instant::now();
                let pages = windows.read();
                fn size(node: &Node) -> usize {
                    1 + node.children.iter().map(size).sum::<usize>()
                }
                println!(
                    "{} pages, {:?} elements, {:?}",
                    pages.len(),
                    pages.iter().map(size).collect::<Vec<_>>(),
                    began.elapsed()
                );
                std::thread::sleep(Duration::from_millis(500));
            }
        }

        /// With `LOUDPAPER_TEST_CHROME`, the process of a Chrome showing a page like Meet's: says what's seen of it.
        #[test]
        #[ignore = "needs a Chrome window and the Accessibility permission"]
        fn reads_a_page_in_chrome() {
            let pid = std::env::var("LOUDPAPER_TEST_CHROME").ok().and_then(|pid| pid.parse().ok()).expect("a process");
            let mut windows = Windows::new(CallApp::Chrome, Page::Meet);
            windows.only = Some(pid);
            let mut reader = CallReader::new(Page::Meet, None);
            let full = |windows: &mut Windows| is_full(&windows.find().expect("Chrome"));
            let before = full(&mut windows);
            let mut seen = Vec::new();
            for _ in 0..12 {
                let began = Instant::now();
                let pages = windows.read();
                let looks: Vec<_> = pages.iter().filter_map(|page| reader.read(0, page)).collect();
                println!("{} pages in {:?}, {:?}: {looks:?}", pages.len(), began.elapsed(), windows.unseen());
                seen.extend(looks);
                std::thread::sleep(Duration::from_millis(500));
            }
            assert!(full(&mut windows), "asked for its pages");
            drop(windows);
            let mut after = Windows::new(CallApp::Chrome, Page::Meet);
            after.only = Some(pid);
            assert_eq!(full(&mut after), before, "left as it was");
            assert!(seen.iter().any(|look| look.talking.is_some()) && seen.iter().any(|look| look.talking.is_none()));
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    // TODO(windows): UI Automation has the same tree
    use voice_core::{
        calls::CallApp,
        names::{Node, Page},
    };

    pub struct Windows;

    impl Windows {
        pub fn new(_: CallApp, _: Page) -> Self {
            Self
        }

        pub fn unseen(&self) -> Option<super::Unseen> {
            None
        }

        pub fn read(&mut self) -> Vec<Node> {
            Vec::new()
        }
    }

    pub fn my_name() -> Option<String> {
        None
    }
}
