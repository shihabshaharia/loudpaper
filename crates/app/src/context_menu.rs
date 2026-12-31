// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The menu a right click opens: the Mac's own, or Windows', so it looks, scrolls and closes as every other app's does.

use gpui::{Context, Window};

type Does<T> = Box<dyn FnOnce(&mut T, &mut Window, &mut Context<T>)>;

/// A line of one.
pub enum Choice<T> {
    Does(String, Does<T>),
    /// It can't be done now.
    Grey(String),
    /// More of them, beside it.
    More(String, Vec<Choice<T>>),
    Rule,
}

/// One that does this.
pub fn choice<T>(
    name: impl Into<String>,
    does: impl FnOnce(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> Choice<T> {
    Choice::Does(name.into(), Box::new(does))
}

/// What's shown of one: the number is what it does.
#[derive(Debug, PartialEq, Eq)]
enum Line {
    Does(String, usize),
    Grey(String),
    More(String, Vec<Line>),
    Rule,
}

/// Puts what each does in a row of its own, and says which.
fn lines<T>(choices: Vec<Choice<T>>, all: &mut Vec<Option<Does<T>>>) -> Vec<Line> {
    let line = |choice| match choice {
        Choice::Does(name, does) => {
            all.push(Some(does));
            Line::Does(name, all.len() - 1)
        }
        Choice::Grey(name) => Line::Grey(name),
        Choice::More(name, more) => Line::More(name, lines(more, all)),
        Choice::Rule => Line::Rule,
    };
    choices.into_iter().map(line).collect()
}

/// Opens it where the pointer is.
pub fn open<T: 'static>(choices: Vec<Choice<T>>, window: &mut Window, cx: &mut Context<T>) {
    let mut all = Vec::new();
    let lines = lines(choices, &mut all);
    let (this, native) = (cx.weak_entity(), window.window_handle());
    let app = cx.to_async();
    system::open(lines, crate::look::is_dark(), move |chosen| {
        let Some(does) = all.get_mut(chosen).and_then(Option::take) else { return };
        let mut app = app.clone();
        // the window may have closed under it
        let _ = native.update(&mut app, |_, window, cx| {
            let _ = this.update(cx, |this, cx| does(this, window, cx));
        });
    });
}

#[cfg(target_os = "macos")]
mod system {
    use super::Line;
    use block2::RcBlock;
    use objc2::{
        DefinedClass, MainThreadOnly, class, define_class, msg_send,
        rc::Retained,
        runtime::{AnyObject, NSObject},
        sel,
    };
    use objc2_foundation::{MainThreadMarker, NSPoint, NSString};
    use std::cell::{Cell, RefCell};

    define_class!(
        // SAFETY: NSObject has no rules for what's made from it, and this one has no Drop
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "LoudpaperMenuChoice"]
        #[ivars = Cell<Option<usize>>]
        struct Chosen;

        impl Chosen {
            #[unsafe(method(choose:))]
            fn choose(&self, item: &AnyObject) {
                // SAFETY: the sender is the menu's item, whose tag is an NSInteger
                let tag: isize = unsafe { msg_send![item, tag] };
                self.ivars().set(usize::try_from(tag).ok());
            }
        }
    );

    impl Chosen {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(Cell::new(None));
            // SAFETY: NSObject's own init
            unsafe { msg_send![super(this), init] }
        }
    }

    fn menu(lines: &[Line], target: &Chosen) -> Retained<AnyObject> {
        // SAFETY: NSMenu's and NSMenuItem's documented methods and argument types, on the main thread
        unsafe {
            let made: Retained<AnyObject> = msg_send![class!(NSMenu), new];
            let _: () = msg_send![&*made, setAutoenablesItems: false];
            for line in lines {
                let item: Retained<AnyObject> = match line {
                    Line::Rule => msg_send![class!(NSMenuItem), separatorItem],
                    Line::Does(name, _) | Line::Grey(name) | Line::More(name, _) => {
                        let item: Retained<AnyObject> = msg_send![class!(NSMenuItem), new];
                        let _: () = msg_send![&*item, setTitle: &*NSString::from_str(name)];
                        item
                    }
                };
                match line {
                    Line::Does(_, number) => {
                        let _: () = msg_send![&*item, setTarget: target];
                        let _: () = msg_send![&*item, setAction: sel!(choose:)];
                        let _: () = msg_send![&*item, setTag: *number as isize];
                    }
                    Line::Grey(_) => {
                        let _: () = msg_send![&*item, setEnabled: false];
                    }
                    Line::More(_, more) => {
                        let _: () = msg_send![&*item, setSubmenu: &*menu(more, target)];
                    }
                    Line::Rule => {}
                }
                let _: () = msg_send![&*made, addItem: &*item];
            }
            made
        }
    }

    pub fn open(lines: Vec<Line>, dark: bool, chosen: impl FnMut(usize) + 'static) {
        let chosen = RefCell::new(chosen);
        let show = RcBlock::new(move |_: *mut AnyObject| {
            let Some(mtm) = MainThreadMarker::new() else { return };
            let target = Chosen::new(mtm);
            let menu = menu(&lines, &target);
            // SAFETY: as above; the mouse's place is on the screen, as popping up over no view wants it
            unsafe {
                let look = if dark { "NSAppearanceNameDarkAqua" } else { "NSAppearanceNameAqua" };
                let look: Option<Retained<NSObject>> =
                    msg_send![class!(NSAppearance), appearanceNamed: &*NSString::from_str(look)];
                let _: () = msg_send![&*menu, setAppearance: look.as_deref()];
                let at: NSPoint = msg_send![class!(NSEvent), mouseLocation];
                let (none, view) = (std::ptr::null::<AnyObject>(), std::ptr::null::<AnyObject>());
                let _: bool = msg_send![&*menu, popUpMenuPositioningItem: none, atLocation: at, inView: view];
            }
            if let Some(number) = target.ivars().take() {
                (chosen.borrow_mut())(number);
            }
        });
        // from the run loop itself, after this click: dictation and a call's notes go on while the menu is open
        // SAFETY: a class method of NSTimer with its documented types; the run loop keeps the block
        unsafe {
            let _: Retained<AnyObject> = msg_send![
                class!(NSTimer),
                scheduledTimerWithTimeInterval: 0f64,
                repeats: false,
                block: &*show
            ];
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub use system::follow_windows;

#[cfg(not(target_os = "macos"))]
mod system {
    use super::Line;
    use std::cell::RefCell;
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM, POINT, WPARAM},
            System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
            UI::{
                Input::KeyboardAndMouse::{GetActiveWindow, GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
                WindowsAndMessaging::{
                    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, HMENU, KillTimer, MF_GRAYED, MF_POPUP,
                    MF_SEPARATOR, MF_STRING, PostMessageW, SetForegroundWindow, SetTimer, TPM_RETURNCMD,
                    TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_NULL,
                },
            },
        },
        core::{HSTRING, PCSTR, w},
    };

    struct Waiting {
        lines: Vec<Line>,
        dark: bool,
        over: HWND,
        chosen: Box<dyn FnMut(usize)>,
    }

    thread_local! {
        static WAITING: RefCell<Option<Waiting>> = const { RefCell::new(None) };
    }

    /// How its menus look: as Windows does, or one of the two whatever Windows does.
    #[derive(Clone, Copy)]
    enum Looks {
        AsWindows = 1,
        Dark = 2,
        Light = 3,
    }

    /// Windows has no documented way to ask for a dark menu; these two, known by number, are what its own programs
    /// call, and they've been there since Windows 10 1903. Where they aren't, menus stay light.
    fn look(looks: Looks) {
        const SET_PREFERRED_APP_MODE: usize = 135;
        const FLUSH_MENU_THEMES: usize = 136;
        // SAFETY: a library of Windows' own, which stays loaded, and its functions with the arguments they take
        unsafe {
            let Ok(themes) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
            let numbered = |number: usize| GetProcAddress(themes, PCSTR(number as *const u8));
            if let (Some(set), Some(flush)) = (numbered(SET_PREFERRED_APP_MODE), numbered(FLUSH_MENU_THEMES)) {
                let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
                let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
                set(looks as i32);
                flush();
            }
        }
    }

    /// The menu of the icon by the clock is dark when Windows is. Call once, as the app starts.
    pub fn follow_windows() {
        look(Looks::AsWindows);
    }

    /// Each does its number and one: nothing chosen is 0.
    fn menu(lines: &[Line]) -> windows::core::Result<HMENU> {
        // an & would underline the letter after it
        let named = |name: &str| HSTRING::from(name.replace('&', "&&"));
        // SAFETY: a menu of our own, filled on the thread that shows it; the texts are copied
        unsafe {
            let made = CreatePopupMenu()?;
            for line in lines {
                match line {
                    Line::Rule => AppendMenuW(made, MF_SEPARATOR, 0, None)?,
                    Line::Does(name, number) => AppendMenuW(made, MF_STRING, number + 1, &named(name))?,
                    Line::Grey(name) => AppendMenuW(made, MF_STRING | MF_GRAYED, 0, &named(name))?,
                    Line::More(name, more) => AppendMenuW(made, MF_POPUP, menu(more)?.0 as usize, &named(name))?,
                }
            }
            Ok(made)
        }
    }

    /// Opens it once the button is let go, as Windows does, and from the message loop itself, after this click:
    /// dictation goes on while the menu is open.
    pub fn open(lines: Vec<Line>, dark: bool, chosen: impl FnMut(usize) + 'static) {
        // SAFETY: the window that was just clicked, on its own thread; the timer is ended when it first has nothing to
        // wait for
        unsafe {
            let over = GetActiveWindow();
            if over.is_invalid() {
                return;
            }
            let waits = Waiting { lines, dark, over, chosen: Box::new(chosen) };
            // one that's still waiting has a timer already
            let before = WAITING.with(|waiting| waiting.borrow_mut().replace(waits));
            if before.is_none() && SetTimer(None, 0, 10, Some(show)) == 0 {
                WAITING.with(|waiting| waiting.borrow_mut().take());
            }
        }
    }

    unsafe extern "system" fn show(_: HWND, _: u32, timer: usize, _: u32) {
        // SAFETY: plain calls with values of our own, on the thread of the window it's over
        unsafe {
            if [VK_LBUTTON, VK_RBUTTON].iter().any(|button| GetAsyncKeyState(i32::from(button.0)) < 0) {
                return;
            }
            let _ = KillTimer(None, timer);
            let Some(mut waiting) = WAITING.with(|waiting| waiting.borrow_mut().take()) else { return };
            let mut at = POINT::default();
            let menu = match GetCursorPos(&mut at).and_then(|()| menu(&waiting.lines)) {
                Ok(menu) => menu,
                Err(error) => return eprintln!("menu: {error}"),
            };
            look(if waiting.dark { Looks::Dark } else { Looks::Light });
            // or a click beside it doesn't close it
            let _ = SetForegroundWindow(waiting.over);
            let chosen = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, waiting.over, None);
            // and so the next one opens at the first click
            let _ = PostMessageW(Some(waiting.over), WM_NULL, WPARAM(0), LPARAM(0));
            // with the ones in it
            let _ = DestroyMenu(menu);
            look(Looks::AsWindows);
            if let Some(number) = usize::try_from(chosen.0).ok().and_then(|chosen| chosen.checked_sub(1)) {
                (waiting.chosen)(number);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_line_does_its_own_whatever_menu_it_is_in() {
        let does = |name: &str| choice::<()>(name, |_, _, _| {});
        let choices = vec![
            does("Open"),
            Choice::Rule,
            Choice::More("Move to".into(), vec![does("Clients"), Choice::Grey("Acme".into())]),
            does("Move to Trash"),
        ];
        let mut all = Vec::new();
        let shown = lines(choices, &mut all);
        assert_eq!(all.len(), 3);
        assert_eq!(
            shown,
            [
                Line::Does("Open".into(), 0),
                Line::Rule,
                Line::More("Move to".into(), vec![Line::Does("Clients".into(), 1), Line::Grey("Acme".into())]),
                Line::Does("Move to Trash".into(), 2),
            ]
        );
    }
}
