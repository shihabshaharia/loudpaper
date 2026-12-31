// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The menus beside the Apple menu, there while a window is open, and the keys that do the same. Whatever can't be done
//! where they are now is grey: the window, and the field with the caret, only take what they can do.

use crate::{
    meetings_window,
    preferences::{Page, REPORT, WHATS_NEW},
    quitting, updates,
};
use gpui::{App, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType, actions};

actions!(
    loudpaper,
    [
        About,
        CheckForUpdates,
        OpenSettings,
        Hide,
        HideOthers,
        ShowAll,
        QuitLoudpaper,
        QuitCompletely,
        StartNotes,
        StopNotes,
        NewFolder,
        CloseWindow,
        Undo,
        Redo,
        Cut,
        Copy,
        Paste,
        SelectAll,
        FindMeetings,
        FindHere,
        AskHere,
        GoHome,
        GoAsk,
        GoActionItems,
        GoDictation,
        GoBack,
        ToggleSide,
        Minimize,
        Zoom,
        ShowWindow,
        WhatsNew,
        Website,
        ReportProblem,
        NextField,
        PreviousField,
    ]
);

const WEBSITE: &str = "https://loudpaper.oclasp.com";

/// With Command on a Mac, and Ctrl elsewhere.
fn keys() -> Vec<KeyBinding> {
    macro_rules! with {
        ($key:literal, $action:expr) => {{
            let (mac, other) = (concat!("cmd-", $key), concat!("ctrl-", $key));
            KeyBinding::new(if cfg!(target_os = "macos") { mac } else { other }, $action, None)
        }};
    }
    let mut keys = vec![
        with!(",", OpenSettings),
        with!("n", StartNotes),
        with!("shift-n", NewFolder),
        with!("w", CloseWindow),
        with!("z", Undo),
        with!("shift-z", Redo),
        with!("x", Cut),
        with!("c", Copy),
        with!("v", Paste),
        with!("a", SelectAll),
        with!("k", FindMeetings),
        with!("f", FindHere),
        with!("j", AskHere),
        with!("1", GoHome),
        with!("2", GoAsk),
        with!("3", GoActionItems),
        with!("4", GoDictation),
        KeyBinding::new("tab", NextField, None),
        KeyBinding::new("shift-tab", PreviousField, None),
    ];
    if cfg!(target_os = "macos") {
        keys.extend([
            KeyBinding::new("cmd-[", GoBack, None),
            KeyBinding::new("cmd-q", QuitLoudpaper, None),
            KeyBinding::new("cmd-h", Hide, None),
            KeyBinding::new("alt-cmd-h", HideOthers, None),
            KeyBinding::new("ctrl-cmd-s", ToggleSide, None),
            KeyBinding::new("cmd-m", Minimize, None),
            KeyBinding::new("cmd-0", ShowWindow, None),
        ]);
    } else {
        keys.extend([KeyBinding::new("ctrl-y", Redo, None), KeyBinding::new("alt-left", GoBack, None)]);
    }
    keys
}

/// `side`: the window's side is shown now.
fn menus(side: bool) -> Vec<Menu> {
    let line = MenuItem::separator;
    vec![
        Menu::new("Loudpaper").items([
            MenuItem::action("About Loudpaper", About),
            MenuItem::action("Check for Updates…", CheckForUpdates),
            line(),
            MenuItem::action("Settings…", OpenSettings),
            line(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            line(),
            MenuItem::action("Hide Loudpaper", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            line(),
            MenuItem::action("Quit Completely", QuitCompletely),
            MenuItem::action("Quit Loudpaper", QuitLoudpaper),
        ]),
        Menu::new("File").items([
            MenuItem::action("Start Meeting Notes", StartNotes),
            MenuItem::action("Stop Meeting Notes", StopNotes),
            line(),
            MenuItem::action("New Folder…", NewFolder),
            line(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            line(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            line(),
            MenuItem::action("Search Meetings", FindMeetings),
            MenuItem::action("Find in Meeting", FindHere),
        ]),
        Menu::new("View").items([
            MenuItem::action("Home", GoHome),
            MenuItem::action("Ask", GoAsk),
            MenuItem::action("Action Items", GoActionItems),
            MenuItem::action("Dictation", GoDictation),
            line(),
            MenuItem::action("Back", GoBack),
            MenuItem::action("Ask About This", AskHere),
            line(),
            MenuItem::action(if side { "Hide Sidebar" } else { "Show Sidebar" }, ToggleSide),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
            line(),
            MenuItem::action("Loudpaper", ShowWindow),
        ]),
        Menu::new("Help").items([
            MenuItem::action("Loudpaper Website", Website),
            MenuItem::action("What’s New", WhatsNew),
            line(),
            MenuItem::action("Report a Problem…", ReportProblem),
        ]),
    ]
}

/// The menus again, for a side that was just folded away or out.
pub fn show(side: bool, cx: &mut App) {
    if cfg!(target_os = "macos") {
        cx.set_menus(menus(side));
        has_help();
    }
}

/// Call once, as the app starts.
pub fn set_up(cx: &mut App) {
    cx.on_action(|_: &About, _| about());
    cx.on_action(|_: &CheckForUpdates, cx| {
        updates::look(true);
        meetings_window::open_settings(Page::General, cx);
    });
    cx.on_action(|_: &OpenSettings, cx| meetings_window::open_settings(Page::General, cx));
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &QuitLoudpaper, cx| {
        meetings_window::close(cx);
        crate::onboarding::close();
    });
    cx.on_action(|_: &QuitCompletely, _| quitting::completely());
    cx.on_action(|_: &Website, cx| cx.open_url(WEBSITE));
    cx.on_action(|_: &WhatsNew, cx| cx.open_url(WHATS_NEW));
    cx.on_action(|_: &ReportProblem, cx| cx.open_url(REPORT));
    cx.bind_keys(keys());
    show(true, cx);
}

/// The Mac's own box with the icon, the version and whose it is.
#[cfg(target_os = "macos")]
fn about() {
    use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
    // SAFETY: a plain action of NSApplication, on the main thread as every menu's is
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![&*app, orderFrontStandardAboutPanel: std::ptr::null::<AnyObject>()];
    }
}

#[cfg(not(target_os = "macos"))]
fn about() {}

/// Tells the Mac which menu is Help: it puts the box to search the menus in it.
#[cfg(target_os = "macos")]
fn has_help() {
    use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
    use objc2_foundation::NSString;
    // SAFETY: getters and a setter of NSApplication, NSMenu and NSMenuItem, on the main thread; each may answer nil
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let bar: Option<Retained<AnyObject>> = msg_send![&*app, mainMenu];
        let Some(bar) = bar else { return };
        let item: Option<Retained<AnyObject>> = msg_send![&*bar, itemWithTitle: &*NSString::from_str("Help")];
        let Some(item) = item else { return };
        let menu: Option<Retained<AnyObject>> = msg_send![&*item, submenu];
        let _: () = msg_send![&*app, setHelpMenu: menu.as_deref()];
    }
}

#[cfg(not(target_os = "macos"))]
fn has_help() {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn no_key_does_two_things_and_every_menu_says_something() {
        let keys = keys();
        let pressed: HashSet<String> = keys.iter().map(|key| format!("{:?}", key.keystrokes())).collect();
        assert_eq!(pressed.len(), keys.len());
        for side in [true, false] {
            assert!(menus(side).iter().all(|menu| !menu.items.is_empty()));
        }
        assert_eq!(menus(true).iter().map(|menu| menu.name.to_string()).collect::<Vec<_>>()[3], "View");
    }
}
