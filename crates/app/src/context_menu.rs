// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The menu a right click opens: the Mac's own, so it looks, scrolls and closes as every other app's does.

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

// TODO(windows): TrackPopupMenu
#[cfg(not(target_os = "macos"))]
mod system {
    pub fn open(_: Vec<super::Line>, _dark: bool, _: impl FnMut(usize) + 'static) {}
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
