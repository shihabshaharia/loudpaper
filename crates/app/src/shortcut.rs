// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The key that's held to talk: Fn on a Mac unless they choose another, or press their own. Windows never sees Fn:
//! there it's Ctrl+Win, the right Alt or the right Ctrl, or their own.

pub mod recording;

pub use system::{
    Shortcut, hands_free, hears_all, listens_free, name, returns, right_alt_types, right_ctrl_heard, sent, use_key,
};

/// What's heard is one for the whole app: one test at a time.
#[cfg(test)]
static KEYS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(target_os = "macos")]
mod system {
    use std::{
        ffi::c_void,
        sync::{
            Mutex,
            atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering},
        },
        time::Instant,
    };
    use voice_core::{
        Millis,
        hold::{Hold, HoldKey, Key, TalkKey},
        talk_key::{ALT, CTRL, Pressed, SHIFT, SUPER, Together},
    };

    use super::recording;

    /// The key held to talk, as [`TalkKey::to_bits`] has it.
    static TALK: AtomicU32 = AtomicU32::new(0);
    /// Which of their own keys are down.
    static TOGETHER: Mutex<Together> = Mutex::new(Together::NEW);

    /// Holds this key to talk from now on.
    pub fn use_key(key: TalkKey) {
        if TalkKey::from_bits(TALK.swap(key.to_bits(), Ordering::Relaxed)) != key {
            if let Ok(mut together) = TOGETHER.lock() {
                *together = Together::NEW;
            }
            eprintln!("hold to talk: {}", key.name());
        }
    }

    /// Only Windows can't say which keys there are.
    pub fn right_ctrl_heard() -> bool {
        false
    }

    pub fn right_alt_types() -> bool {
        false
    }

    fn talk() -> TalkKey {
        TalkKey::from_bits(TALK.load(Ordering::Relaxed))
    }

    /// The key held to talk, as it's shown.
    pub fn name() -> &'static str {
        talk().name()
    }

    /// It with Space, for hands-free.
    pub fn hands_free() -> &'static str {
        talk().hands_free()
    }

    const HID_SYSTEM_STATE: i32 = 1;
    const FN_KEY: u16 = 0x3F;
    const RIGHT_OPTION_KEY: u16 = 0x3D;
    const RIGHT_COMMAND_KEY: u16 = 0x36;
    const RIGHT_CONTROL_KEY: u16 = 0x3E;
    const FN_FLAG: u64 = 0x80_0000;
    /// Shift, Control, Option and Command. Not Caps Lock, which may just be on.
    const MODIFIER_FLAGS: u64 = 0x1E_0000;
    const SHIFT_FLAG: u64 = 0x2_0000;
    const CONTROL_FLAG: u64 = 0x4_0000;
    const OPTION_FLAG: u64 = 0x8_0000;
    const COMMAND_FLAG: u64 = 0x10_0000;
    /// Which side's ⌥ or ⌘ is down: the flags macOS calls device-dependent.
    const LEFT_OPTION_FLAG: u64 = 0x20;
    const RIGHT_OPTION_FLAG: u64 = 0x40;
    const LEFT_COMMAND_FLAG: u64 = 0x08;
    const RIGHT_COMMAND_FLAG: u64 = 0x10;
    const LEFT_CONTROL_FLAG: u64 = 0x01;
    const RIGHT_CONTROL_FLAG: u64 = 0x2000;
    /// Each key that's only held: its code, which it is, whether it's the right-hand one, and its own flag.
    const SIDES: [(u16, u8, bool, u64); 8] = [
        (0x3B, CTRL, false, LEFT_CONTROL_FLAG),
        (RIGHT_CONTROL_KEY, CTRL, true, RIGHT_CONTROL_FLAG),
        (0x3A, ALT, false, LEFT_OPTION_FLAG),
        (RIGHT_OPTION_KEY, ALT, true, RIGHT_OPTION_FLAG),
        (0x38, SHIFT, false, 0x02),
        (0x3C, SHIFT, true, 0x04),
        (0x37, SUPER, false, LEFT_COMMAND_FLAG),
        (RIGHT_COMMAND_KEY, SUPER, true, RIGHT_COMMAND_FLAG),
    ];

    /// Which of ⌃, ⌥, ⇧ and ⌘ are down, on either side.
    fn held_in(flags: u64) -> u8 {
        [(CONTROL_FLAG, CTRL), (OPTION_FLAG, ALT), (SHIFT_FLAG, SHIFT), (COMMAND_FLAG, SUPER)]
            .into_iter()
            .filter(|(flag, _)| flags & flag != 0)
            .fold(0, |held, (_, which)| held | which)
    }

    /// Whether every key pressed is heard, as it has to be for them to press their own: not until Accessibility is
    /// allowed.
    pub fn hears_all() -> bool {
        tap_alive()
    }

    /// The key's code. Their own may have none, being several that are only held.
    fn code_of(key: TalkKey) -> Option<u16> {
        match key {
            TalkKey::Fn => Some(FN_KEY),
            TalkKey::RightOption => Some(RIGHT_OPTION_KEY),
            TalkKey::RightCommand => Some(RIGHT_COMMAND_KEY),
            TalkKey::RightControl => Some(RIGHT_CONTROL_KEY),
            TalkKey::Own(own) => own.code(),
        }
    }

    /// Whether these flags say `key` is down. For their own, whether those of it that are only held are.
    fn talk_down(key: TalkKey, flags: u64) -> bool {
        if let TalkKey::Own(own) = key {
            return held_in(flags) & own.held == own.held;
        }
        flags
            & match key {
                TalkKey::Fn => FN_FLAG,
                TalkKey::RightOption => RIGHT_OPTION_FLAG,
                TalkKey::RightCommand => RIGHT_COMMAND_FLAG,
                TalkKey::RightControl => RIGHT_CONTROL_FLAG,
                TalkKey::Own(_) => 0,
            }
            != 0
    }

    /// Whether a modifier other than `key` itself is down: the right-hand ⌥ sets the same flag as the left.
    fn other_modifier(key: TalkKey, flags: u64) -> bool {
        let mut down = flags & MODIFIER_FLAGS;
        match key {
            TalkKey::Own(own) => return held_in(flags) & !own.held != 0,
            TalkKey::RightControl if flags & LEFT_CONTROL_FLAG == 0 => down &= !CONTROL_FLAG,
            TalkKey::RightOption if flags & LEFT_OPTION_FLAG == 0 => down &= !OPTION_FLAG,
            TalkKey::RightCommand if flags & LEFT_COMMAND_FLAG == 0 => down &= !COMMAND_FLAG,
            _ => {}
        }
        down != 0
    }
    const KEY_DOWN: u32 = 10;
    const KEY_UP: u32 = 11;
    /// Fn or a modifier went down or came up.
    const FLAGS_CHANGED: u32 = 12;
    const SPACE_KEY: u16 = 0x31;
    const ESCAPE_KEY: u16 = 0x35;
    /// What macOS makes of a tap of Fn (🌐) for its own use of that key: the emoji picker, or the next input source.
    const GLOBE_KEY: u16 = 0xB3;
    /// Keyboard event fields: whether it's a repeat of a key held down, the key's code, and the process that made it.
    const REPEAT_FIELD: u32 = 8;
    const KEYCODE_FIELD: u32 = 9;
    const MADE_BY_FIELD: u32 = 41;
    /// macOS turns off a tap that was too slow, or for secure input; it says so with these.
    const TAP_TIMED_OUT: u32 = 0xFFFF_FFFE;
    const TAP_TURNED_OFF: u32 = 0xFFFF_FFFF;
    /// How often to try again to hear the keys, until Accessibility is allowed.
    const RETRY_MS: Millis = 5_000;
    /// How often the tap is checked on: 1 s.
    const CHECK_MS: Millis = 1_000;
    /// How long the app's own paste may take to show up as key presses.
    const PASTE_MS: Millis = 200;

    type Callback = extern "C" fn(*mut c_void, u32, *mut c_void, *mut c_void) -> *mut c_void;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
        fn CGEventSourceFlagsState(state: i32) -> u64;
        fn CGEventSourceCounterForEventType(state: i32, event: u32) -> u32;
        fn CGEventTapCreate(
            tap: u32,
            place: u32,
            options: u32,
            mask: u64,
            callback: Callback,
            user: *mut c_void,
        ) -> *mut c_void;
        fn CGEventTapEnable(tap: *mut c_void, enable: bool);
        fn CGEventTapIsEnabled(tap: *mut c_void) -> bool;
        fn CGEventGetIntegerValueField(event: *mut c_void, field: u32) -> i64;
        fn CGEventGetFlags(event: *mut c_void) -> u64;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopCommonModes: *const c_void;
        fn CFMachPortCreateRunLoopSource(allocator: *const c_void, port: *mut c_void, order: isize) -> *mut c_void;
        fn CFRunLoopGetCurrent() -> *mut c_void;
        fn CFRunLoopRun();
        fn CFRunLoopAddSource(run_loop: *mut c_void, source: *mut c_void, mode: *const c_void);
        fn CFRelease(object: *const c_void);
    }

    /// The tap, so it can be turned back on from inside itself.
    static TAP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    /// What was pressed since the app last looked, whether a modifier was down, and when. Never which key, other than
    /// Fn, Space, and Return while it listens hands-free.
    static HEARD: Mutex<Vec<(Key, bool, Instant)>> = Mutex::new(Vec::new());
    /// A Space was held back: its repeats and its coming up are too, also when Fn comes up first.
    static SPACE_HELD: AtomicBool = AtomicBool::new(false);
    /// What macOS makes of a tap of Fn was held back since the app last looked, for the log.
    static GLOBE_HELD: AtomicBool = AtomicBool::new(false);
    /// How many times Return was pressed, in any app.
    static RETURNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    /// Return and the keypad's Enter.
    const RETURN_KEYS: [i64; 2] = [0x24, 0x4C];

    /// Listening hands-free: Return ends it, instead of going to the app in front.
    static FREE: AtomicBool = AtomicBool::new(false);
    /// A Return was held back: its repeats and its coming up are too.
    static RETURN_HELD: AtomicBool = AtomicBool::new(false);

    /// Whether it's listening with nobody holding the key.
    pub fn listens_free(free: bool) {
        FREE.store(free, Ordering::Relaxed);
    }

    /// The app pressed Return itself, which isn't heard: what's typed was sent.
    pub fn sent() {
        RETURNS.fetch_add(1, Ordering::Relaxed);
    }

    /// How many times Return has been pressed since Loudpaper started: what's typed may have been sent since.
    pub fn returns() -> u64 {
        RETURNS.load(Ordering::Relaxed)
    }

    /// Hears each key as it's pressed, in order, so none is missed while the app is busy. It only notes what
    /// [`Key`] says. Fn+Space is held back from the app in front, or it would type a space; and so is what macOS makes
    /// of a tap of Fn, or the emoji picker would open over a dictation.
    extern "C" fn hear(_: *mut c_void, kind: u32, event: *mut c_void, _: *mut c_void) -> *mut c_void {
        if kind == TAP_TIMED_OUT || kind == TAP_TURNED_OFF {
            let tap = TAP.load(Ordering::Relaxed);
            if !tap.is_null() {
                // SAFETY: the tap lives as long as the app
                unsafe { CGEventTapEnable(tap, true) };
            }
            return event;
        }
        // SAFETY: a key event macOS hands to the tap, valid for this call
        let field = |field| unsafe { CGEventGetIntegerValueField(event, field) };
        // SAFETY: as above
        let flags = unsafe { CGEventGetFlags(event) };
        // the app's own paste: nobody pressed it
        if field(MADE_BY_FIELD) == i64::from(std::process::id()) {
            return event;
        }
        let code = field(KEYCODE_FIELD);
        if recording::is_on() {
            return if record(kind, code, flags, field(REPEAT_FIELD) != 0) { event } else { std::ptr::null_mut() };
        }
        let key = talk();
        let modifier = other_modifier(key, flags);
        let (space, globe) = (code == i64::from(SPACE_KEY), code == i64::from(GLOBE_KEY));
        let note = |key| {
            if let Ok(mut heard) = HEARD.lock() {
                heard.push((key, modifier, Instant::now()));
            }
        };
        match kind {
            // only the key itself: arrows, Home, End and others set Fn's flag too
            FLAGS_CHANGED if let TalkKey::Own(own) = key => {
                let talks = TOGETHER.lock().ok().and_then(|mut keys| keys.held(own, held_in(flags)));
                note(talks.map_or(Key::Modifier, Key::Talk));
            }
            KEY_DOWN | KEY_UP
                if let TalkKey::Own(own) = key
                    && own.code().map(i64::from) == Some(code)
                    && let Ok(mut keys) = TOGETHER.lock()
                    && let (talks, true) = keys.key(own, held_in(flags), kind == KEY_DOWN) =>
            {
                // it's for talking, so it does nothing else
                if let Some(down) = talks {
                    note(Key::Talk(down));
                }
                return std::ptr::null_mut();
            }
            FLAGS_CHANGED if code_of(key).map(i64::from) == Some(code) => note(Key::Talk(talk_down(key, flags))),
            FLAGS_CHANGED => note(Key::Modifier),
            // held to talk with another key, Fn is macOS's again
            _ if globe && key == TalkKey::Fn => {
                GLOBE_HELD.store(true, Ordering::Relaxed);
                return std::ptr::null_mut();
            }
            KEY_DOWN if field(REPEAT_FIELD) == 0 => {
                let returned = RETURN_KEYS.contains(&code);
                // Shift+Return and the like are the app's own, for a new line
                let ends = returned && !modifier && FREE.swap(false, Ordering::Relaxed);
                if returned {
                    RETURN_HELD.store(ends, Ordering::Relaxed);
                    if !ends {
                        RETURNS.fetch_add(1, Ordering::Relaxed);
                    }
                }
                note(match () {
                    () if ends => Key::Return,
                    () if space => Key::Space,
                    () => Key::Other,
                });
                if space {
                    let down = match key {
                        TalkKey::Own(_) => TOGETHER.lock().is_ok_and(|keys| keys.is_down()),
                        _ => talk_down(key, flags),
                    };
                    SPACE_HELD.store(down && !modifier, Ordering::Relaxed);
                }
            }
            _ => {}
        }
        let held = kind != FLAGS_CHANGED
            && (space && SPACE_HELD.load(Ordering::Relaxed)
                || RETURN_KEYS.contains(&code) && RETURN_HELD.load(Ordering::Relaxed));
        if held { std::ptr::null_mut() } else { event }
    }

    /// They're pressing the key they want to talk with. Whether the app in front gets this one too: only those that are
    /// held, which do nothing by themselves.
    fn record(kind: u32, code: i64, flags: u64, repeat: bool) -> bool {
        let code = u16::try_from(code).unwrap_or(u16::MAX);
        if kind == FLAGS_CHANGED {
            if let Some((_, which, right, flag)) = SIDES.iter().find(|side| side.0 == code) {
                recording::press(Pressed::Held { which: *which, right: *right, down: flags & flag != 0 });
            } else if code == FN_KEY {
                recording::press(Pressed::Fn { down: flags & FN_FLAG != 0 });
            }
            return true;
        }
        match code {
            _ if kind != KEY_DOWN || repeat || code == GLOBE_KEY => {}
            ESCAPE_KEY => recording::give_up(),
            _ => recording::press(Pressed::Key(code)),
        }
        false
    }

    /// The tap still hears the keys, switched on again if macOS had switched it off without saying so.
    fn tap_alive() -> bool {
        let tap = TAP.load(Ordering::Relaxed);
        if tap.is_null() {
            return false;
        }
        // SAFETY: the tap lives as long as the app
        unsafe {
            if !CGEventTapIsEnabled(tap) {
                CGEventTapEnable(tap, true);
            }
            CGEventTapIsEnabled(tap)
        }
    }

    /// Starts hearing the keys, on a thread of its own: every key on the Mac waits for the tap, so it must never wait
    /// for the app. False until Accessibility is allowed.
    fn tap_keys() -> bool {
        let mask = (1 << KEY_DOWN) | (1 << KEY_UP) | (1 << FLAGS_CHANGED);
        // SAFETY: plain calls; the tap is kept for the life of the app
        let tap = unsafe { CGEventTapCreate(1, 0, 0, mask, hear, std::ptr::null_mut()) };
        if tap.is_null() {
            return false;
        }
        TAP.store(tap, Ordering::Relaxed);
        let run = move || {
            let tap = TAP.load(Ordering::Relaxed);
            // SAFETY: the tap lives as long as the app; this thread's run loop serves only it
            unsafe {
                let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
                CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopCommonModes);
                CFRelease(source);
                CGEventTapEnable(tap, true);
                CFRunLoopRun();
            }
        };
        std::thread::Builder::new().name("keys".into()).spawn(run).is_ok()
    }

    /// Fn isn't a key global shortcuts can use, so this hears every key. Where macOS doesn't let it (Accessibility isn't
    /// allowed yet, or a password is being typed) it looks at the keyboard instead: whether Fn or a modifier is down,
    /// and how many ordinary keys have been pressed. Which key, only to tell Space and Escape.
    #[derive(Default)]
    pub struct Shortcut {
        key: HoldKey,
        pasted_at: Option<Millis>,
        presses: u32,
        /// Escape repeats while held: only going down counts.
        escape_down: bool,
        tapped: bool,
        /// The last events came from looking, not hearing.
        looking: bool,
        /// When hearing the keys was last tried.
        tried_at: Option<Millis>,
        /// When the tap was last checked on.
        checked_at: Millis,
        /// macOS turned the tap off and won't let it back on.
        tap_off: bool,
    }

    impl Shortcut {
        pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
            Ok(Self::default())
        }

        pub fn events(&mut self, now: Millis) -> Vec<Hold> {
            let talk = talk();
            // SAFETY: plain values in and out, callable from any thread
            let (key_down, flags, presses) = unsafe {
                (
                    code_of(talk).is_none_or(|code| CGEventSourceKeyState(HID_SYSTEM_STATE, code)),
                    CGEventSourceFlagsState(HID_SYSTEM_STATE),
                    CGEventSourceCounterForEventType(HID_SYSTEM_STATE, KEY_DOWN),
                )
            };
            // A tap macOS turned off and won't let back on (Accessibility taken away and given back while running)
            // hears nothing: the keyboard is looked at instead, until it's on again.
            if self.tapped && now.saturating_sub(self.checked_at) >= CHECK_MS {
                self.checked_at = now;
                let off = !tap_alive();
                if std::mem::replace(&mut self.tap_off, off) != off {
                    let how = if off { "stopped letting it hear the keys" } else { "lets it hear the keys again" };
                    eprintln!("{}: macOS {how}", talk.name());
                }
            }
            if !self.tapped && self.tried_at.is_none_or(|at| now.saturating_sub(at) >= RETRY_MS) {
                self.tapped = tap_keys();
                if !self.tapped && self.tried_at.is_none() {
                    eprintln!("{}: Space will also type until Accessibility is allowed", talk.hands_free());
                }
                self.tried_at = Some(now);
            }
            // which key, only when one was pressed
            let pressed = std::mem::replace(&mut self.presses, presses) != presses;
            // SAFETY: as above
            let is_down = |key| pressed && unsafe { CGEventSourceKeyState(HID_SYSTEM_STATE, key) };
            // arrows can set Fn's flag too, but they count as another key, so they never start a dictation
            let down = match talk {
                TalkKey::Own(_) => key_down && talk_down(talk, flags),
                _ => key_down || talk_down(talk, flags),
            };
            let heard = HEARD.lock().map(|mut heard| std::mem::take(&mut *heard)).unwrap_or_default();
            if recording::is_on() {
                self.key = HoldKey::default();
                return Vec::new();
            }
            // while a password is being typed, macOS lets no app hear the keys
            let looking = !self.tapped || self.tap_off || crate::deliver::in_password_field();
            if std::mem::replace(&mut self.looking, looking) != looking {
                // each counts the keys its own way
                self.key.skip_keys(presses);
            }
            let mut events: Vec<Hold> = Vec::new();
            if looking {
                let mut modifier = other_modifier(talk, flags);
                if self.pasted_at.is_some_and(|at| now.saturating_sub(at) < PASTE_MS) {
                    self.key.skip_keys(presses);
                    modifier = false;
                }
                if down && matches!(talk, TalkKey::Own(own) if own.code().is_some()) {
                    // their own key is an ordinary one, and not one of the others
                    self.key.skip_keys(presses);
                }
                events.extend(self.key.update(down, modifier, is_down(SPACE_KEY), presses, now));
            } else {
                if GLOBE_HELD.swap(false, Ordering::Relaxed) {
                    eprintln!("Fn: kept macOS's own use of it away");
                }
                let pasted = self.pasted_at.is_some_and(|at| now.saturating_sub(at) < PASTE_MS);
                // a paste may also look like someone else's
                for (key, modifier, at) in heard
                    .into_iter()
                    .filter(|(key, ..)| !pasted || matches!(key, Key::Talk(_) | Key::Space | Key::Return))
                {
                    let at = now.saturating_sub(at.elapsed().as_millis() as Millis);
                    events.extend(self.key.hear(key, modifier, at));
                }
                // its coming up wasn't heard, as when a password field took over meanwhile
                if self.key.is_down() && !down {
                    events.extend(self.key.hear(Key::Talk(false), false, now));
                }
                events.extend(self.key.wait(now));
            }
            // SAFETY: as above
            let escape = unsafe { CGEventSourceKeyState(HID_SYSTEM_STATE, ESCAPE_KEY) };
            if escape && !std::mem::replace(&mut self.escape_down, escape) {
                events.push(Hold::Escape);
            }
            self.escape_down = escape;
            events
        }

        /// The dictation ended without the key: by Escape, or the time limit.
        pub fn ended(&mut self) {
            self.key.ended();
        }

        /// The app just pressed paste itself.
        pub fn pasted(&mut self, now: Millis) {
            self.pasted_at = Some(now);
        }

        /// Whether it keeps listening with the key up.
        pub fn is_hands_free(&self) -> bool {
            self.key.is_hands_free()
        }

        /// Whether the key is down, so the next look should come soon.
        pub fn is_busy(&self) -> bool {
            !self.key.is_up()
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{super::KEYS, *};

        #[link(name = "ApplicationServices", kind = "framework")]
        unsafe extern "C" {
            fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> *mut c_void;
            fn CGEventSetFlags(event: *mut c_void, flags: u64);
            fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
        }

        /// What the tap does with an event like this one, which is made here and never pressed: whether the app in
        /// front, or Spotlight, gets it.
        fn passes(kind: u32, code: u16, down: bool, flags: u64) -> bool {
            // SAFETY: an event of our own, let go after the call
            unsafe {
                let event = CGEventCreateKeyboardEvent(std::ptr::null(), code, down);
                CGEventSetFlags(event, flags);
                // as from a keyboard: the app's own presses are let through unheard
                CGEventSetIntegerValueField(event, MADE_BY_FIELD, 0);
                let after = hear(std::ptr::null_mut(), kind, event, std::ptr::null_mut());
                CFRelease(event);
                !after.is_null()
            }
        }

        #[test]
        fn return_while_hands_free_is_kept_from_the_app_once() {
            let _one = KEYS.lock();
            for code in [0x24, 0x4C] {
                listens_free(false);
                assert!(passes(KEY_DOWN, code, true, 0), "not listening, it's the app's");
                assert!(passes(KEY_UP, code, false, 0));
                listens_free(true);
                assert!(passes(KEY_DOWN, code, true, 0x2_0000), "Shift+Return is a new line");
                assert!(passes(KEY_UP, code, false, 0x2_0000));
                HEARD.lock().unwrap().clear();
                assert!(!passes(KEY_DOWN, code, true, 0));
                assert!(!passes(KEY_UP, code, false, 0));
                assert!(matches!(HEARD.lock().unwrap()[..], [(Key::Return, false, _)]));
                assert!(passes(KEY_DOWN, code, true, 0), "the next is the app's again");
            }
        }

        #[test]
        fn space_with_whichever_key_is_chosen_goes_hands_free() {
            let _one = KEYS.lock();
            let keys = [
                (TalkKey::Fn, FN_FLAG),
                (TalkKey::RightOption, OPTION_FLAG | RIGHT_OPTION_FLAG),
                (TalkKey::RightCommand, COMMAND_FLAG | RIGHT_COMMAND_FLAG),
                (TalkKey::RightControl, CONTROL_FLAG | RIGHT_CONTROL_FLAG),
            ];
            for (talk, flags) in keys {
                use_key(talk);
                HEARD.lock().unwrap().clear();
                let code = code_of(talk).unwrap();
                assert!(passes(FLAGS_CHANGED, code, true, flags));
                assert!(!passes(KEY_DOWN, SPACE_KEY, true, flags), "{talk:?}: the space is held back");
                assert!(!passes(KEY_UP, SPACE_KEY, false, flags), "{talk:?}: and its coming up");
                assert!(passes(FLAGS_CHANGED, code, false, 0));
                assert!(passes(FLAGS_CHANGED, code, true, flags));
                let heard = std::mem::take(&mut *HEARD.lock().unwrap());
                let mut key = HoldKey::default();
                let mut free = Vec::new();
                let holds: Vec<Hold> = heard
                    .into_iter()
                    .zip((0..).step_by(300))
                    .filter_map(|((what, modifier, _), at)| {
                        let hold = key.hear(what, modifier, at);
                        free.push(key.is_hands_free());
                        hold
                    })
                    .collect();
                // the key, Space, the key let go: still listening; the key again: done
                assert_eq!(free, [false, true, true, false], "{talk:?}");
                assert_eq!(holds, [Hold::Start, Hold::Stop], "{talk:?}");
            }
            // the other side's ⌘ with Space is still Spotlight's
            assert!(passes(KEY_DOWN, SPACE_KEY, true, COMMAND_FLAG | LEFT_COMMAND_FLAG));
            use_key(TalkKey::Fn);
        }

        /// What was heard since the last time, without when.
        fn taken() -> Vec<(Key, bool)> {
            std::mem::take(&mut *HEARD.lock().unwrap()).into_iter().map(|(key, modifier, _)| (key, modifier)).collect()
        }

        #[test]
        fn their_own_keys_talk_and_type_nothing() {
            let _one = KEYS.lock();
            const D: u16 = 0x02;
            use_key(TalkKey::from_word("ctrl+alt+d").unwrap());
            taken();
            let two = CONTROL_FLAG | OPTION_FLAG;
            assert!(passes(FLAGS_CHANGED, 0x3B, true, CONTROL_FLAG));
            assert!(passes(FLAGS_CHANGED, 0x3A, true, two));
            assert!(!passes(KEY_DOWN, D, true, two), "it doesn't type");
            assert!(!passes(KEY_DOWN, SPACE_KEY, true, two), "hands-free");
            assert!(passes(FLAGS_CHANGED, 0x3A, false, CONTROL_FLAG));
            assert!(!passes(KEY_UP, D, false, CONTROL_FLAG));
            let heard = [Key::Modifier, Key::Modifier, Key::Talk(true), Key::Space, Key::Talk(false)];
            assert_eq!(taken(), heard.map(|key| (key, false)));
            assert!(passes(KEY_DOWN, D, true, 0) && passes(KEY_UP, D, false, 0), "a D by itself types");
            assert!(passes(KEY_DOWN, D, true, CONTROL_FLAG), "and ⌃D is the app's");
            taken();

            use_key(TalkKey::from_word("ctrl+win").unwrap());
            assert!(passes(FLAGS_CHANGED, 0x3B, true, CONTROL_FLAG));
            assert!(passes(FLAGS_CHANGED, 0x37, true, CONTROL_FLAG | COMMAND_FLAG));
            assert!(passes(FLAGS_CHANGED, 0x3B, false, COMMAND_FLAG));
            assert_eq!(
                taken(),
                [(Key::Modifier, false), (Key::Talk(true), false), (Key::Talk(false), true)].map(|(k, _)| (k, false))
            );
            use_key(TalkKey::Fn);
        }

        #[test]
        fn a_key_pressed_to_choose_it_goes_to_no_app() {
            let _one = KEYS.lock();
            taken();
            let mut asking = Some(recording::Asking::begin());
            assert!(!passes(KEY_DOWN, 0x02, true, 0), "a D, which can't be it");
            assert_eq!(recording::Asking::look(&mut asking, true), recording::Look::Changed);
            assert!(passes(FLAGS_CHANGED, 0x3E, true, CONTROL_FLAG | RIGHT_CONTROL_FLAG));
            assert!(passes(FLAGS_CHANGED, 0x3E, false, 0));
            let chosen = recording::Look::Chosen(TalkKey::RightControl);
            assert_eq!(recording::Asking::look(&mut asking, true), chosen);
            assert_eq!(taken(), [], "none of it talks");
            assert!(passes(KEY_DOWN, 0x02, true, 0));
            asking = Some(recording::Asking::begin());
            assert!(!passes(KEY_DOWN, ESCAPE_KEY, true, 0));
            assert_eq!(recording::Asking::look(&mut asking, true), recording::Look::Changed);
            assert!(asking.is_none());
            taken();
        }

        #[test]
        fn the_right_hand_key_is_told_from_the_left_and_from_other_modifiers() {
            // right ⌥ down: the generic ⌥ flag and its right-hand one
            let right_option = OPTION_FLAG | RIGHT_OPTION_FLAG;
            assert!(talk_down(TalkKey::RightOption, right_option));
            assert!(!other_modifier(TalkKey::RightOption, right_option), "itself isn't another key");
            // the left one is someone's shortcut
            let left_option = OPTION_FLAG | LEFT_OPTION_FLAG;
            assert!(!talk_down(TalkKey::RightOption, left_option));
            assert!(other_modifier(TalkKey::RightOption, right_option | LEFT_OPTION_FLAG), "both sides down");
            assert!(other_modifier(TalkKey::RightOption, right_option | 0x2_0000), "with Shift");
            let right_command = COMMAND_FLAG | RIGHT_COMMAND_FLAG;
            assert!(talk_down(TalkKey::RightCommand, right_command));
            assert!(!other_modifier(TalkKey::RightCommand, right_command));
            assert!(other_modifier(TalkKey::RightCommand, COMMAND_FLAG | LEFT_COMMAND_FLAG));
            // Fn as before: any of the four is another key
            assert!(talk_down(TalkKey::Fn, FN_FLAG) && !other_modifier(TalkKey::Fn, FN_FLAG));
            assert!(other_modifier(TalkKey::Fn, FN_FLAG | OPTION_FLAG));
            assert!(!talk_down(TalkKey::RightCommand, FN_FLAG));
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use std::{
        sync::{
            Mutex,
            atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering},
            mpsc,
        },
        time::Instant,
    };
    use voice_core::{
        Millis,
        hold::{Hold, HoldKey, Key, TalkKey},
        talk_key::{ALT, CTRL, Pressed, SHIFT, SUPER, Together},
    };
    use windows::{
        Win32::{
            Foundation::{LPARAM, LRESULT, WPARAM},
            System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW},
            UI::{
                Input::KeyboardAndMouse::{
                    GetAsyncKeyState, GetKeyboardLayoutList, HKL, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS,
                    KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyExW, SendInput, ToUnicodeEx,
                    VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_F9, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
                    VK_RCONTROL, VK_RETURN, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SPACE,
                },
                WindowsAndMessaging::{
                    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, SetWindowsHookExW,
                    WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
                },
            },
        },
        core::w,
    };

    use super::recording;

    /// The key held to talk, as [`TalkKey::to_bits`] has it.
    static TALK: AtomicU32 = AtomicU32::new(0);
    /// Which of their own keys are down.
    static TOGETHER: Mutex<Together> = Mutex::new(Together::NEW);
    /// Alt or the Windows key is held for us: see [`mask`].
    static MASK: AtomicBool = AtomicBool::new(false);
    /// What was pressed since the app last looked, whether a modifier was down, and when. Never which key, other than
    /// the talk key, Space, and Return while it listens hands-free.
    static HEARD: Mutex<Vec<(Key, bool, Instant)>> = Mutex::new(Vec::new());
    /// The ordinary key that's down, so its repeats aren't more presses.
    static DOWN: AtomicU32 = AtomicU32::new(0);
    /// Which of [`MODIFIERS`] are down.
    static MODIFIERS_DOWN: AtomicU8 = AtomicU8::new(0);
    static RIGHT_CTRL: AtomicBool = AtomicBool::new(false);
    static TALK_DOWN: AtomicBool = AtomicBool::new(false);
    static SPACE_HELD: AtomicBool = AtomicBool::new(false);
    static RETURN_HELD: AtomicBool = AtomicBool::new(false);
    static FREE: AtomicBool = AtomicBool::new(false);
    static RETURNS: AtomicU64 = AtomicU64::new(0);

    const MODIFIERS: [u32; 8] = [
        VK_LSHIFT.0 as u32,
        VK_RSHIFT.0 as u32,
        VK_LCONTROL.0 as u32,
        VK_RCONTROL.0 as u32,
        VK_LMENU.0 as u32,
        VK_RMENU.0 as u32,
        VK_LWIN.0 as u32,
        VK_RWIN.0 as u32,
    ];

    pub fn use_key(key: TalkKey) {
        if TalkKey::from_bits(TALK.swap(key.to_bits(), Ordering::Relaxed)) != key {
            if let Ok(mut together) = TOGETHER.lock() {
                *together = Together::NEW;
            }
            TALK_DOWN.store(false, Ordering::Relaxed);
            eprintln!("hold to talk: {}", key.name());
        }
    }

    /// Whether the right Ctrl was ever pressed since the app opened: nothing else says that the keyboard has one.
    pub fn right_ctrl_heard() -> bool {
        RIGHT_CTRL.load(Ordering::Relaxed)
    }

    /// Whether the right Alt is for typing here: some installed layout has a letter or a sign on it, or Avro is
    /// installed, whose layouts can.
    pub fn right_alt_types() -> bool {
        has_avro() || layouts().into_iter().any(types_with_alt_gr)
    }

    fn has_avro() -> bool {
        let mut key = HKEY::default();
        // SAFETY: a fixed name and a place for the key, which is closed again
        unsafe {
            let found =
                RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"Software\OmicronLab\Avro Keyboard"), None, KEY_READ, &mut key);
            found.is_ok() && RegCloseKey(key).is_ok()
        }
    }

    fn layouts() -> Vec<HKL> {
        // SAFETY: first how many there are, then no more than there's room for
        unsafe {
            let mut all = vec![HKL::default(); GetKeyboardLayoutList(None).max(0) as usize];
            let written = GetKeyboardLayoutList(Some(&mut all)).max(0) as usize;
            all.truncate(written);
            all
        }
    }

    /// Whether any key types something in this layout with the right Alt, which is Ctrl and Alt together.
    fn types_with_alt_gr(layout: HKL) -> bool {
        let mut held = [0_u8; 256];
        for key in [VK_CONTROL, VK_LCONTROL, VK_MENU, VK_RMENU] {
            held[usize::from(key.0)] = 0x80;
        }
        // digits and letters, then the signs around them, which are in other places on other keyboards
        (0x30..=0x5A_u32).chain(0xBA..=0xE2).any(|code| {
            let mut typed = [0_u16; 8];
            // SAFETY: both are as long as they're said to be. 4 is not to change what's being typed meanwhile
            let count = unsafe {
                let place = MapVirtualKeyExW(code, MAPVK_VK_TO_VSC, Some(layout));
                ToUnicodeEx(code, place, &held, &mut typed, 4, Some(layout))
            };
            // below 0 is an accent, waiting for its letter
            count < 0 || count > 0 && typed[0] > 0x20
        })
    }

    fn talk() -> TalkKey {
        TalkKey::from_bits(TALK.load(Ordering::Relaxed))
    }

    pub fn name() -> &'static str {
        talk().name()
    }

    pub fn hands_free() -> &'static str {
        talk().hands_free()
    }

    /// Windows needs no permission for it.
    pub fn hears_all() -> bool {
        true
    }

    pub fn listens_free(free: bool) {
        FREE.store(free, Ordering::Relaxed);
    }

    pub fn sent() {
        RETURNS.fetch_add(1, Ordering::Relaxed);
    }

    pub fn returns() -> u64 {
        RETURNS.load(Ordering::Relaxed)
    }

    /// The names are the Mac's: what each is here is what [`TalkKey::name`] says. 0 for their own, looked at apart.
    fn code_of(key: TalkKey) -> u32 {
        u32::from(match key {
            TalkKey::Fn | TalkKey::RightControl => VK_RCONTROL.0,
            TalkKey::RightOption => VK_RMENU.0,
            TalkKey::RightCommand => VK_F9.0,
            TalkKey::Own(_) => 0,
        })
    }

    /// Which of Ctrl, Alt, Shift and Windows each two of [`MODIFIERS`] are, the left and the right.
    const KINDS: [u8; 4] = [SHIFT, CTRL, ALT, SUPER];

    /// Which of them are down, on either side.
    fn held_now() -> u8 {
        let down = MODIFIERS_DOWN.load(Ordering::Relaxed);
        (0..4).filter(|n| down >> (2 * n) & 3 != 0).fold(0, |held, n| held | KINDS[n])
    }

    /// Windows opens Start, or an app its menu, when the Windows key or Alt comes up and nothing was pressed with it.
    /// So something is: a number that's no key's, which does nothing.
    fn mask() {
        let press = |flags: KEYBD_EVENT_FLAGS| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0xE8),
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: enigo::EVENT_MARKER as usize,
                },
            },
        };
        let both = [press(KEYBD_EVENT_FLAGS(0)), press(KEYEVENTF_KEYUP)];
        // SAFETY: two whole events, read during the call
        unsafe { SendInput(&both, size_of::<INPUT>() as i32) };
    }

    /// They're pressing the key they want to talk with. Whether the app in front is kept from this one: all but those
    /// that are held, which do nothing by themselves.
    fn record(code: u32, place: Option<usize>, down: bool) -> bool {
        if let Some(n) = place {
            let which = KINDS[n / 2];
            if down && which & (ALT | SUPER) != 0 {
                MASK.store(true, Ordering::Relaxed);
            }
            recording::press(Pressed::Held { which, right: n % 2 == 1, down });
            return false;
        }
        if !down {
            let _ = DOWN.compare_exchange(code, 0, Ordering::Relaxed, Ordering::Relaxed);
        } else if DOWN.swap(code, Ordering::Relaxed) != code {
            if code == u32::from(VK_ESCAPE.0) {
                recording::give_up();
            } else {
                recording::press(Pressed::Key(code as u16));
            }
        }
        true
    }

    /// Whether a modifier other than the talk key is down.
    fn other_modifier(talk: u32) -> bool {
        if let TalkKey::Own(own) = self::talk() {
            return held_now() & !own.held != 0;
        }
        let mut down = MODIFIERS_DOWN.load(Ordering::Relaxed);
        for (n, code) in MODIFIERS.iter().enumerate() {
            // where the right Alt is AltGr, Windows presses the left Control with it
            if *code == talk || talk == u32::from(VK_RMENU.0) && *code == u32::from(VK_LCONTROL.0) {
                down &= !(1 << n);
            }
        }
        down != 0
    }

    /// What's done with a key: whether the app in front is kept from it.
    fn heard(code: u32, down: bool) -> bool {
        let key = talk();
        let talk = code_of(key);
        let place = MODIFIERS.iter().position(|modifier| *modifier == code);
        if let Some(n) = place {
            if down {
                MODIFIERS_DOWN.fetch_or(1 << n, Ordering::Relaxed);
            } else {
                MODIFIERS_DOWN.fetch_and(!(1 << n), Ordering::Relaxed);
            }
        }
        if recording::is_on() {
            return record(code, place, down);
        }
        let modifier = other_modifier(talk);
        let note = |key| {
            if let Ok(mut heard) = HEARD.lock() {
                heard.push((key, modifier, Instant::now()));
            }
        };
        if let TalkKey::Own(own) = key
            && let Ok(mut keys) = TOGETHER.lock()
        {
            let (talks, kept) = match place {
                Some(_) => (keys.held(own, held_now()), false),
                None if own.code().map(u32::from) == Some(code) => keys.key(own, held_now(), down),
                None => (None, false),
            };
            if let Some(down) = talks {
                TALK_DOWN.store(down, Ordering::Relaxed);
                if down && own.held & (ALT | SUPER) != 0 {
                    MASK.store(true, Ordering::Relaxed);
                }
                note(Key::Talk(down));
            }
            if talks.is_some() || kept {
                return kept;
            }
        }
        if code == talk {
            TALK_DOWN.store(down, Ordering::Relaxed);
            if down && key == TalkKey::RightOption {
                MASK.store(true, Ordering::Relaxed);
            }
            note(Key::Talk(down));
            // a key that does something by itself doesn't, while it's the one to talk with
            return place.is_none();
        }
        if place.is_some() {
            note(Key::Modifier);
            return false;
        }
        let (space, returned) = (code == u32::from(VK_SPACE.0), code == u32::from(VK_RETURN.0));
        if down && DOWN.swap(code, Ordering::Relaxed) != code {
            // Shift+Return and the like are the app's own, for a new line
            let ends = returned && !modifier && FREE.swap(false, Ordering::Relaxed);
            if returned {
                RETURN_HELD.store(ends, Ordering::Relaxed);
                if !ends {
                    RETURNS.fetch_add(1, Ordering::Relaxed);
                }
            }
            note(match () {
                () if ends => Key::Return,
                () if space => Key::Space,
                () => Key::Other,
            });
            if space {
                SPACE_HELD.store(TALK_DOWN.load(Ordering::Relaxed) && !modifier, Ordering::Relaxed);
            }
        }
        if !down {
            let _ = DOWN.compare_exchange(code, 0, Ordering::Relaxed, Ordering::Relaxed);
        }
        space && SPACE_HELD.load(Ordering::Relaxed) || returned && RETURN_HELD.load(Ordering::Relaxed)
    }

    fn is_down(code: u32) -> bool {
        // SAFETY: a plain value in and out
        unsafe { GetAsyncKeyState(code as i32) < 0 }
    }

    /// Hears each key as it's pressed, in order. Every key waits for this, so it only notes what [`Key`] says.
    unsafe extern "system" fn hear(code: i32, what: WPARAM, event: LPARAM) -> LRESULT {
        if code >= 0 {
            // SAFETY: with a code of 0 or more, Windows hands a key event that's valid for this call
            let key = unsafe { &*(event.0 as *const KBDLLHOOKSTRUCT) };
            let down = matches!(what.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            // by a person's finger, not a program
            if down && key.vkCode == u32::from(VK_RCONTROL.0) && !key.flags.contains(LLKHF_INJECTED) {
                RIGHT_CTRL.store(true, Ordering::Relaxed);
            }
            // the app's own paste: nobody pressed it
            if key.dwExtraInfo != enigo::EVENT_MARKER as usize && heard(key.vkCode, down) {
                return LRESULT(1);
            }
        }
        // SAFETY: passed on as it came
        unsafe { CallNextHookEx(None, code, what, event) }
    }

    /// Hears the keys on a thread of its own, which must never wait for the app.
    fn hear_keys() -> Result<(), String> {
        let (tell, told) = mpsc::channel();
        let run = move || {
            // SAFETY: the hook is a function of this program, and lives as long as this thread, which is as long as the app
            unsafe {
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hear), None, 0);
                let _ = tell.send(hook.as_ref().map(|_| ()).map_err(ToString::to_string));
                let mut message = MSG::default();
                while hook.is_ok() && GetMessageW(&mut message, None, 0, 0).0 > 0 {}
            }
        };
        std::thread::Builder::new().name("keys".into()).spawn(run).map_err(|error| error.to_string())?;
        told.recv().map_err(|error| error.to_string())?
    }

    /// Hears every key, to hold one to talk. Windows needs no permission for it.
    pub struct Shortcut {
        key: HoldKey,
        escape_down: bool,
        /// What was held at the last look, and since when.
        held: (u8, Millis),
    }

    impl Shortcut {
        pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
            hear_keys()?;
            Ok(Self { key: HoldKey::default(), escape_down: false, held: (0, 0) })
        }

        pub fn events(&mut self, now: Millis) -> Vec<Hold> {
            if MASK.swap(false, Ordering::Relaxed) {
                mask();
            }
            self.let_go_unheard(now);
            let mut events: Vec<Hold> = Vec::new();
            if recording::is_on() {
                self.key = HoldKey::default();
                return events;
            }
            let heard = HEARD.lock().map(|mut heard| std::mem::take(&mut *heard)).unwrap_or_default();
            for (key, modifier, at) in heard {
                let at = now.saturating_sub(at.elapsed().as_millis() as Millis);
                events.extend(self.key.hear(key, modifier, at));
            }
            // its coming up wasn't heard, as when the screen was locked or a program run by an administrator is in front
            if self.key.is_down() && !is_down(code_of(talk())) && place_is_modifier() {
                events.extend(self.key.hear(Key::Talk(false), false, now));
            }
            events.extend(self.key.wait(now));
            let escape = is_down(u32::from(VK_ESCAPE.0));
            if escape && !std::mem::replace(&mut self.escape_down, escape) {
                events.push(Hold::Escape);
            }
            self.escape_down = escape;
            events
        }

        /// Windows doesn't say that a key came up while the screen was locked: Win+L would leave the Windows key down
        /// for good. Only what hasn't changed for a second is looked at, since a key is heard before Windows says it's
        /// down.
        fn let_go_unheard(&mut self, now: Millis) {
            let down = MODIFIERS_DOWN.load(Ordering::Relaxed);
            if down != self.held.0 {
                self.held = (down, now);
            }
            if down == 0 || now.saturating_sub(self.held.1) < 1_000 {
                return;
            }
            for (n, code) in MODIFIERS.iter().enumerate() {
                if down & 1 << n != 0 && !is_down(*code) {
                    MODIFIERS_DOWN.fetch_and(!(1 << n), Ordering::Relaxed);
                }
            }
            if let TalkKey::Own(own) = talk()
                && let Ok(mut keys) = TOGETHER.lock()
                && keys.held(own, held_now()) == Some(false)
                && let Ok(mut heard) = HEARD.lock()
            {
                TALK_DOWN.store(false, Ordering::Relaxed);
                heard.push((Key::Talk(false), false, Instant::now()));
            }
        }

        pub fn pasted(&mut self, _now: Millis) {}

        pub fn ended(&mut self) {
            self.key.ended();
        }

        pub fn is_hands_free(&self) -> bool {
            self.key.is_hands_free()
        }

        pub fn is_busy(&self) -> bool {
            !self.key.is_up()
        }
    }

    /// A key kept from the app in front isn't one Windows says is down.
    fn place_is_modifier() -> bool {
        MODIFIERS.contains(&code_of(talk()))
    }

    #[cfg(test)]
    mod tests {
        use super::{super::KEYS, *};

        #[test]
        fn their_own_keys_talk_and_type_nothing() {
            let _one = KEYS.lock();
            let taken = || std::mem::take(&mut *HEARD.lock().unwrap()).into_iter().map(|(key, m, _)| (key, m));
            let (ctrl, win) = (u32::from(VK_LCONTROL.0), u32::from(VK_LWIN.0));
            use_key(TalkKey::from_word("ctrl+win").unwrap());
            taken().for_each(drop);
            assert!(!heard(ctrl, true) && !heard(win, true));
            assert!(MASK.swap(false, Ordering::Relaxed), "or Start opens when they come up");
            assert!(heard(u32::from(VK_SPACE.0), true), "hands-free, and not the next keyboard language");
            assert!(heard(u32::from(VK_SPACE.0), false));
            heard(win, false);
            heard(ctrl, false);
            let keys = [Key::Modifier, Key::Talk(true), Key::Space, Key::Talk(false), Key::Modifier];
            assert!(taken().eq(keys.map(|key| (key, false))));

            use_key(TalkKey::from_word("ctrl+shift+d").unwrap());
            taken().for_each(drop);
            assert!(!heard(0x44, true) && !heard(0x44, false), "a D by itself types");
            heard(ctrl, true);
            assert!(!heard(0x44, true) && !heard(0x44, false), "and Ctrl+D is the app's");
            heard(u32::from(VK_RSHIFT.0), true);
            taken().for_each(drop);
            assert!(heard(0x44, true) && heard(0x44, true) && heard(0x44, false));
            assert!(taken().eq([(Key::Talk(true), false), (Key::Talk(false), false)]));
            heard(u32::from(VK_RSHIFT.0), false);
            heard(ctrl, false);
            use_key(TalkKey::Fn);
            taken().for_each(drop);
        }

        /// Layouts Windows comes with, looked at without adding them to the ones installed.
        #[test]
        fn the_right_alt_types_on_some_layouts() {
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                KLF_NOTELLSHELL, LoadKeyboardLayoutW, UnloadKeyboardLayout,
            };
            let before = layouts();
            let types = |name| {
                // SAFETY: a fixed name, and unloaded only if it wasn't there
                unsafe {
                    let layout = LoadKeyboardLayoutW(name, KLF_NOTELLSHELL).unwrap();
                    let types = types_with_alt_gr(layout);
                    if !before.contains(&layout) {
                        let _ = UnloadKeyboardLayout(layout);
                    }
                    types
                }
            };
            assert!(!types(w!("00000409")), "US");
            assert!(types(w!("00000407")), "German: @ and the euro sign");
            assert!(types(w!("00020409")), "US International");
        }

        #[test]
        fn a_key_pressed_to_choose_it_goes_to_no_app() {
            use recording::{Asking, Look};
            let _one = KEYS.lock();
            HEARD.lock().unwrap().clear();
            let mut asking = Some(Asking::begin());
            assert!(heard(0x44, true) && heard(0x44, false), "a D, which can't be it");
            assert_eq!(Asking::look(&mut asking, true), Look::Changed);
            for (code, down) in [(VK_LCONTROL.0, true), (VK_LWIN.0, true), (VK_LWIN.0, false), (VK_LCONTROL.0, false)] {
                assert!(!heard(u32::from(code), down));
            }
            assert_eq!(Asking::look(&mut asking, true), Look::Chosen(TalkKey::default()));
            asking = Some(Asking::begin());
            assert!(heard(u32::from(VK_ESCAPE.0), true) && heard(u32::from(VK_ESCAPE.0), false));
            assert_eq!(Asking::look(&mut asking, true), Look::Changed);
            assert!(asking.is_none() && HEARD.lock().unwrap().is_empty());
        }

        #[test]
        fn the_talk_key_space_and_return_are_heard_and_kept_back_as_they_should_be() {
            let _one = KEYS.lock();
            let taken = || std::mem::take(&mut *HEARD.lock().unwrap()).into_iter().map(|(key, m, _)| (key, m));
            use_key(TalkKey::Fn);
            taken().for_each(drop);
            assert!(!heard(u32::from(VK_RCONTROL.0), true), "Control is still Control for the app in front");
            assert!(!heard(0x41, true));
            assert!(!heard(0x41, true), "a repeat");
            assert!(!heard(0x41, false));
            assert!(!heard(u32::from(VK_RCONTROL.0), false));
            assert!(taken().eq([(Key::Talk(true), false), (Key::Other, false), (Key::Talk(false), false)]));
            heard(u32::from(VK_LSHIFT.0), true);
            listens_free(true);
            assert!(!heard(u32::from(VK_RETURN.0), true), "Shift+Return is a new line");
            heard(u32::from(VK_RETURN.0), false);
            heard(u32::from(VK_LSHIFT.0), false);
            taken().for_each(drop);
            assert!(heard(u32::from(VK_RETURN.0), true));
            assert!(heard(u32::from(VK_RETURN.0), false));
            assert!(taken().eq([(Key::Return, false)]));
            assert!(!heard(u32::from(VK_RETURN.0), true), "the next is the app's again");
            heard(u32::from(VK_RETURN.0), false);
            use_key(TalkKey::RightCommand);
            assert!(heard(u32::from(VK_F9.0), true) && heard(u32::from(VK_F9.0), false), "F9 does nothing else");
            use_key(TalkKey::RightOption);
            taken().for_each(drop);
            // AltGr: the left Control comes with it
            heard(u32::from(VK_LCONTROL.0), true);
            heard(u32::from(VK_RMENU.0), true);
            assert!(taken().eq([(Key::Modifier, false), (Key::Talk(true), false)]));
            heard(u32::from(VK_RMENU.0), false);
            heard(u32::from(VK_LCONTROL.0), false);
            use_key(TalkKey::Fn);
            taken().for_each(drop);
        }
    }
}
