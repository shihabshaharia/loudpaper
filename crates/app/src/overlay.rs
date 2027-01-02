// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Windows that float over other apps with only what's drawn in them: the pill, the meeting bar and its boxes. They
//! never take the cursor from the app in front, and clicks beside what's drawn go to what's underneath.

#[cfg(target_os = "macos")]
use gpui::point;
use gpui::{Bounds, Div, Pixels, Point, Window, canvas, prelude::*, px};
use std::{cell::RefCell, rc::Rc};

/// Just off something drawn still counts as on it, so it sees the mouse leave.
const NEAR: Pixels = px(8.);

/// Where things were drawn in a window: only there it takes clicks.
#[derive(Default)]
pub struct Drawn {
    parts: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    takes_clicks: bool,
}

/// The mouse, from the window's top left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mouse {
    pub at: Point<Pixels>,
    pub pressed: bool,
    /// On something drawn,
    pub on: bool,
    /// or just off it.
    pub near: bool,
}

impl Drawn {
    /// Call before everything is drawn again.
    pub fn clear(&self) {
        self.parts.borrow_mut().clear();
    }

    /// For a new window, which starts out letting clicks through.
    pub fn reset(&mut self) {
        self.clear();
        self.takes_clicks = false;
    }

    /// Remembers where `part` is drawn. It has to be placed (`relative` or `absolute`).
    pub fn seen(&self, part: Div) -> Div {
        let parts = self.parts.clone();
        part.child(
            canvas(move |bounds, _, _| parts.borrow_mut().push(bounds), |_, _, _, _| {})
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
        )
    }

    /// Call at every look while the window is open: it takes clicks only where something is drawn.
    pub fn mouse(&mut self, window: &Window) -> Mouse {
        let (at, pressed) = mouse(window).unwrap_or_default();
        let parts = self.parts.borrow();
        let near = parts.iter().any(|bounds| bounds.dilate(NEAR).contains(&at));
        let on = parts.iter().any(|bounds| bounds.contains(&at));
        if self.takes_clicks != near {
            self.takes_clicks = near;
            take_clicks(window, near);
        }
        Mouse { at, pressed, on, near }
    }
}

/// The window as macOS knows it.
#[cfg(target_os = "macos")]
fn native(window: &Window) -> Option<objc2::rc::Retained<objc2::runtime::AnyObject>> {
    use objc2::{msg_send, runtime::AnyObject};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::AppKit(handle) => {
            let view: *mut AnyObject = handle.ns_view.as_ptr().cast();
            // SAFETY: GPUI's own view, alive while `window` is; NSView.window returns an object or nil
            unsafe { msg_send![view, window] }
        }
        _ => None,
    }
}

/// Takes away the edge and shadow macOS gives every window, so only what's drawn shows, then puts it on screen. Clicks
/// go through to what's underneath until [`Drawn::mouse`] says otherwise.
#[cfg(target_os = "macos")]
pub fn float(window: &Window) -> impl FnOnce() + use<> {
    use objc2::msg_send;

    const NONACTIVATING_PANEL: usize = 1 << 7;
    let native = native(window);
    // run after GPUI has let go of the window: macOS calls back into it
    move || {
        let Some(native) = native else { return };
        // SAFETY: NSPanel methods with their documented argument types, on the main thread GPUI runs on
        unsafe {
            let _: () = msg_send![&*native, setStyleMask: NONACTIVATING_PANEL];
            let _: () = msg_send![&*native, setHasShadow: false];
            // a click on it leaves the cursor, and so the next paste, where they were
            let _: () = msg_send![&*native, setBecomesKeyOnlyIfNeeded: true];
            let _: () = msg_send![&*native, setHidesOnDeactivate: false];
            let _: () = msg_send![&*native, setIgnoresMouseEvents: true];
            let _: () = msg_send![&*native, orderFrontRegardless];
        }
    }
}

/// Gives what macOS draws of an ordinary window, its edge and its three buttons, the look the rest of it has.
#[cfg(target_os = "macos")]
pub fn dress(window: &Window, dark: bool) -> impl FnOnce() + use<> {
    use objc2::{class, msg_send, rc::Retained, runtime::NSObject};
    use objc2_foundation::NSString;

    let native = native(window);
    // run after GPUI has let go of the window: macOS calls back into it
    move || {
        let Some(native) = native else { return };
        let name = NSString::from_str(if dark { "NSAppearanceNameDarkAqua" } else { "NSAppearanceNameAqua" });
        // SAFETY: a class method that takes a name, and an NSWindow property, on the main thread
        unsafe {
            let look: Option<Retained<NSObject>> = msg_send![class!(NSAppearance), appearanceNamed: &*name];
            let _: () = msg_send![&*native, setAppearance: look.as_deref()];
        }
    }
}

/// Puts an ordinary window where it was when it was last open, and has the Mac remember where it goes from now on.
#[cfg(target_os = "macos")]
pub fn keep_place(window: &Window) -> impl FnOnce() + use<> {
    use objc2::msg_send;
    use objc2_foundation::NSString;

    let native = native(window);
    // run after GPUI has let go of the window: macOS calls back into it
    move || {
        // a copy being tried out has no place of its own to keep
        let Some(native) = native.filter(|_| crate::onboarding::bundle().is_some()) else { return };
        // SAFETY: an NSWindow method that takes a name, on the main thread
        let _: bool = unsafe { msg_send![&*native, setFrameAutosaveName: &*NSString::from_str("Loudpaper")] };
    }
}

/// Where the mouse is in the window, from its top left, and whether a button is down.
#[cfg(target_os = "macos")]
fn mouse(window: &Window) -> Option<(Point<Pixels>, bool)> {
    use objc2::{class, msg_send};
    use objc2_foundation::{NSPoint, NSRect};

    let native = native(window)?;
    // SAFETY: plain getters with their documented types, on the main thread
    let (at, frame, buttons): (NSPoint, NSRect, usize) = unsafe {
        (
            msg_send![class!(NSEvent), mouseLocation],
            msg_send![&*native, frame],
            msg_send![class!(NSEvent), pressedMouseButtons],
        )
    };
    let from_top = frame.origin.y + frame.size.height - at.y;
    Some((point(px((at.x - frame.origin.x) as f32), px(from_top as f32)), buttons != 0))
}

/// Whether the window takes clicks, or lets them through.
#[cfg(target_os = "macos")]
fn take_clicks(window: &Window, takes: bool) {
    use objc2::msg_send;

    if let Some(native) = native(window) {
        // SAFETY: an NSWindow method with its documented argument, on the main thread
        let _: () = unsafe { msg_send![&*native, setIgnoresMouseEvents: !takes] };
    }
}

/// The small windows other apps have floating above everything, as their own messages do: macOS's number for
/// each, and where it is on the screen.
/// macOS tells this without any permission; not what's in them.
#[cfg(target_os = "macos")]
pub fn others() -> Vec<(u32, Bounds<Pixels>)> {
    use core_foundation::{
        array::CFArray,
        base::{CFType, TCFType},
        dictionary::CFDictionary,
        number::CFNumber,
        string::CFString,
    };
    use gpui::size;
    use objc2_app_kit::NSRunningApplication;
    use std::ffi::c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCopyWindowInfo(options: u32, relative_to: u32) -> *const c_void;
    }
    const ON_SCREEN_ONLY: u32 = 1;
    /// Bigger than this isn't a message, but something laid over the screen.
    const LARGEST: (f64, f64) = (700., 500.);
    /// Fainter than this can't be seen.
    const FAINTEST: f64 = 0.05;
    /// macOS puts its notifications in one window as big as the screen, there only while one shows. They're at its top
    /// right, under the menu bar, about this far down.
    const NOTIFICATIONS: &str = "com.apple.notificationcenterui";
    const NOTIFICATION: (f64, f64) = (380., 130.);

    type Info = CFDictionary<CFString, CFType>;
    let number = |info: &Info, key: &'static str| {
        info.find(CFString::from_static_string(key)).and_then(|value| value.downcast::<CFNumber>()?.to_f64())
    };
    // SAFETY: plain values in; an array of dictionaries comes back owned, or null
    let windows: CFArray<Info> = unsafe {
        let windows = CGWindowListCopyWindowInfo(ON_SCREEN_ONLY, 0);
        if windows.is_null() {
            return Vec::new();
        }
        CFArray::wrap_under_create_rule(windows.cast())
    };
    let place = |info: &Info| {
        if number(info, "kCGWindowLayer")? <= 0. || number(info, "kCGWindowAlpha")? < FAINTEST {
            return None;
        }
        let pid = number(info, "kCGWindowOwnerPID")? as i32;
        if pid == std::process::id() as i32 {
            return None;
        }
        let bounds = info.find(CFString::from_static_string("kCGWindowBounds"))?.downcast::<CFDictionary>()?;
        // SAFETY: CGWindow.h: a dictionary of X, Y, Width and Height
        let bounds: Info = unsafe { CFDictionary::wrap_under_get_rule(bounds.as_concrete_TypeRef()) };
        let [mut x, y, mut width, mut height] =
            ["X", "Y", "Width", "Height"].map(|key| number(&bounds, key).unwrap_or(0.));
        if width > LARGEST.0 || height > LARGEST.1 {
            let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
            if app.bundleIdentifier()?.to_string() != NOTIFICATIONS {
                return None;
            }
            x += width - NOTIFICATION.0;
            (width, height) = NOTIFICATION;
        }
        let (origin, size) = (point(px(x as f32), px(y as f32)), size(px(width as f32), px(height as f32)));
        Some((number(info, "kCGWindowNumber")? as u32, Bounds { origin, size }))
    };
    windows.iter().filter_map(|info| place(&info)).collect()
}

// TODO(windows): EnumWindows, the topmost ones
#[cfg(not(target_os = "macos"))]
pub fn others() -> Vec<(u32, Bounds<Pixels>)> {
    Vec::new()
}

/// The window as Windows knows it.
#[cfg(not(target_os = "macos"))]
fn native(window: &Window) -> Option<windows::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(windows::Win32::Foundation::HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// It opened there already: see `window_place`.
#[cfg(not(target_os = "macos"))]
pub fn keep_place(_window: &Window) -> impl FnOnce() + use<> {
    || {}
}

// TODO(windows): GetWindowPlacement, kept beside the settings
#[cfg(not(target_os = "macos"))]
pub fn keep_place(_window: &Window) -> impl FnOnce() + use<> {
    || {}
}

#[cfg(not(target_os = "macos"))]
fn mouse(window: &Window) -> Option<(Point<Pixels>, bool)> {
    use windows::Win32::{
        Foundation::POINT,
        Graphics::Gdi::ScreenToClient,
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
            WindowsAndMessaging::GetCursorPos,
        },
    };
    let native = native(window)?;
    let mut at = POINT::default();
    // SAFETY: a point of our own to fill in, and a window that's alive while `window` is
    let pressed = unsafe {
        GetCursorPos(&mut at).ok()?;
        ScreenToClient(native, &mut at).ok().ok()?;
        [VK_LBUTTON, VK_RBUTTON].iter().any(|button| GetAsyncKeyState(i32::from(button.0)) < 0)
    };
    let scale = window.scale_factor();
    Some((gpui::point(px(at.x as f32 / scale), px(at.y as f32 / scale)), pressed))
}

/// What Windows draws of an ordinary window, its bar and its edge, dark when the rest of it is, and its bar the colour of
/// the page under it: Windows 10 leaves that one as it is.
#[cfg(not(target_os = "macos"))]
pub fn dress(window: &Window, dark: bool) -> impl FnOnce() + use<> {
    use windows::{
        Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
        core::BOOL,
    };
    let native = native(window);
    move || {
        let Some(native) = native else { return };
        // blue first, as Windows has it
        let crate::look::Shade(light_page, dark_page) = crate::look::PAGE;
        let page = if dark { dark_page } else { light_page }.swap_bytes() >> 8;
        let dark = BOOL::from(dark);
        // SAFETY: a window of the app's own, and values of the size that's said
        unsafe {
            let size = size_of::<BOOL>() as u32;
            let _ = DwmSetWindowAttribute(native, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), size);
            let _ =
                DwmSetWindowAttribute(native, DWMWA_CAPTION_COLOR, (&raw const page).cast(), size_of::<u32>() as u32);
        }
    }
}

/// Takes away the frame Windows gives every window, whose top edge would show as a line, and leaves what's drawn in it
/// where it was.
#[cfg(not(target_os = "macos"))]
fn unframe(native: windows::Win32::Foundation::HWND) {
    use windows::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        UI::WindowsAndMessaging::{
            GWL_STYLE, GetClientRect, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
            SetWindowLongPtrW, SetWindowPos, WS_CAPTION, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
        },
    };
    let (mut inside, mut at) = (RECT::default(), POINT::default());
    // SAFETY: a window of the app's own, asked and told on the thread that made it, and places of our own to fill in
    unsafe {
        if GetClientRect(native, &mut inside).is_err() || !ClientToScreen(native, &mut at).as_bool() {
            return;
        }
        let now = GetWindowLongPtrW(native, GWL_STYLE) as u32;
        let bare = (now & !(WS_CAPTION | WS_THICKFRAME | WS_SYSMENU).0) | WS_POPUP.0;
        SetWindowLongPtrW(native, GWL_STYLE, bare as i32 as isize);
        let flags = SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER;
        let _ = SetWindowPos(native, None, at.x, at.y, inside.right, inside.bottom, flags);
    }
}

/// Changes how the window behaves: `on` are added, `off` taken away.
#[cfg(not(target_os = "macos"))]
fn restyle(native: windows::Win32::Foundation::HWND, on: u32, off: u32) {
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW};
    // SAFETY: a window of the app's own, asked and told on the thread that made it
    unsafe {
        let now = GetWindowLongPtrW(native, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(native, GWL_EXSTYLE, ((now | on) & !off) as isize);
    }
}

#[cfg(not(target_os = "macos"))]
fn take_clicks(window: &Window, takes: bool) {
    use windows::Win32::UI::WindowsAndMessaging::WS_EX_TRANSPARENT;
    if let Some(native) = native(window) {
        let through = WS_EX_TRANSPARENT.0;
        if takes { restyle(native, 0, through) } else { restyle(native, through, 0) }
    }
}

/// Puts it on screen above everything, without taking the cursor from the app in front: a click on it doesn't either.
/// Clicks go through to what's underneath until [`Drawn::mouse`] says otherwise.
#[cfg(not(target_os = "macos"))]
pub fn float(window: &Window) -> impl FnOnce() + use<> {
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_TOPMOST, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
    };
    let native = native(window);
    // run after GPUI has let go of the window: Windows calls back into it
    move || {
        let Some(native) = native else { return };
        unframe(native);
        // clicks only go through to another program's window when it's layered too
        restyle(native, (WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT).0, 0);
        // SAFETY: a window of the app's own, on the thread that made it
        unsafe {
            let _ = ShowWindow(native, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(native, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}
