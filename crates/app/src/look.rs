// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! How Loudpaper looks: its fonts, colours and small icons, and the parts its windows are made of. Sizes and
//! colours are the ones in the mock-up.

use crate::motion::{Ease, Glide, mix};
use gpui::{
    AnyElement, App, BoxShadow, Div, ElementId, FontWeight, Hsla, Image, ImageFormat, MouseButton, Rgba, Role,
    SharedString, Stateful, Svg, Toggled, Window, WindowAppearance, div, img, point, prelude::*, px, svg,
};
use std::{
    borrow::Cow,
    cell::Cell,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};
use voice_core::{calls::CallPlace, settings::Look};

/// Everything but titles.
pub const FONT: &str = "Hanken Grotesk";
pub const TITLE_FONT: &str = "Besley";

pub const DARK: u32 = 0x141413;
/// On dark.
pub const LIGHT: u32 = 0xfaf9f5;
pub const LIGHT_QUIET: u32 = 0xb0aea5;
pub const LIGHT_BODY: u32 = 0xcfcdc4;
/// A light button, on dark.
pub const BUTTON: u32 = 0xf0eee6;
/// The bars of a voice.
pub const VOICE: u32 = 0xd97757;
pub const GOOD: u32 = 0xe8a78d;
pub const WARN: u32 = 0xfebe29;
/// Behind light words.
pub const RED_FILL: u32 = 0xb3283a;
pub const RED_PRESSED: u32 = 0x9a2231;

/// A colour of the windows: in the light look, and in the dark one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shade(pub u32, pub u32);

impl From<u32> for Shade {
    /// The same in both.
    fn from(colour: u32) -> Self {
        Self(colour, colour)
    }
}

impl Shade {
    fn now(self) -> u32 {
        if is_dark() { self.1 } else { self.0 }
    }
}

/// Words: plain, quieter, quietest.
pub const INK: Shade = Shade(0x141413, 0xfaf9f5);
pub const INK_BODY: Shade = Shade(0x3d3d3a, 0xdedcd1);
pub const INK_QUIET: Shade = Shade(0x6b6a64, 0xb0aea5);
/// Behind a window, its side, and the boxes on it.
pub const PAGE: Shade = Shade(0xfaf9f5, 0x141413);
pub const SIDE: Shade = Shade(0xf0eee6, 0x1d1d1b);
pub const CARD: Shade = Shade(0xffffff, 0x262624);
/// Behind a box to write in, and its edge: seen at once on the page, also in the dark.
pub const FIELD: Shade = Shade(0xffffff, 0x30302d);
pub const EDGE: Shade = Shade(0x8c8a82, 0x8f8d85);
/// Words and signs that stand out a little.
pub const CLAY: Shade = Shade(0xa04a28, 0xe8a78d);
/// Words about something gone wrong, or that can't be undone.
pub const RED: Shade = Shade(0xb3283a, 0xf08a94);
pub const SWITCH_ON: Shade = Shade(0xa04a28, 0xc6613f);
pub const SWITCH_OFF: Shade = Shade(0xb0aea5, 0x5e5d59);
/// The edge of a field being typed in, and selected words.
pub const TYPING: Shade = Shade(0xc6613f, 0xd97757);
pub const SELECTION: Shade = Shade(0xf1cdbd, 0x6b3a26);
/// A warning: behind it, and its words.
pub const WARNING: Shade = Shade(0xfff3d6, 0x3d3013);
pub const WARNING_INK: Shade = Shade(0x8b4e23, 0xf4c56a);

// see-through, for `rgba`
/// Edges, and the one of something pointed at; thinner, a line between two things.
pub const LINE: Shade = Shade(0x3d3d3a2e, 0xffffff26);
pub const LINE_POINTED: Shade = Shade(0x3d3d3a66, 0xffffff59);
pub const HAIRLINE: Shade = Shade(0x3d3d3a1f, 0xffffff1f);
/// Soft fills, from the faintest.
pub const FAINT: Shade = Shade(0x3d3d3a0a, 0xffffff0a);
pub const SOFTER: Shade = Shade(0x3d3d3a0f, 0xffffff0f);
pub const SOFT: Shade = Shade(0x3d3d3a14, 0xffffff14);
pub const CHOSEN: Shade = Shade(0x3d3d3a1f, 0xffffff1f);
/// Behind what you said yourself.
pub const YOURS: Shade = Shade(0xc6613f26, 0xc6613f40);
/// `PAGE`, seen through completely: where a page fades out.
pub const NO_PAGE: Shade = Shade(0xfaf9f500, 0x14141300);
/// Over the window, behind a question.
pub const DIMMED: Shade = Shade(0x14141333, 0x00000080);

static IS_DARK: AtomicBool = AtomicBool::new(false);

/// The windows have the dark look now.
pub fn is_dark() -> bool {
    IS_DARK.load(Ordering::Relaxed)
}

/// Gives the windows the look chosen, or the Mac's own; asked often, since the Mac may change its.
pub fn follow(chosen: Look, cx: &mut App) {
    let dark = match chosen {
        Look::Light => false,
        Look::Dark => true,
        Look::System => matches!(cx.window_appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark),
    };
    if IS_DARK.swap(dark, Ordering::Relaxed) != dark {
        cx.refresh_windows();
    }
}

/// `gpui::rgb`, of a colour that may have two looks.
pub fn rgb(colour: impl Into<Shade>) -> Rgba {
    gpui::rgb(colour.into().now())
}

/// `gpui::rgba`, likewise.
pub fn rgba(colour: impl Into<Shade>) -> Rgba {
    gpui::rgba(colour.into().now())
}

/// Between two colours: `part` of the way.
pub fn blend(from: Rgba, to: Rgba, part: f32) -> Rgba {
    let mix = |from, to| crate::motion::mix(from, to, part);
    Rgba { r: mix(from.r, to.r), g: mix(from.g, to.g), b: mix(from.b, to.b), a: mix(from.a, to.a) }
}

/// The fonts come inside the app. Without them it's drawn in the Mac's own.
pub fn load_fonts(cx: &App) {
    // one file for each weight: from a single file with all of them, GPUI only ever draws the regular one
    let fonts: [&'static [u8]; 5] = [
        include_bytes!("../assets/fonts/HankenGrotesk-400.ttf"),
        include_bytes!("../assets/fonts/HankenGrotesk-500.ttf"),
        include_bytes!("../assets/fonts/HankenGrotesk-600.ttf"),
        include_bytes!("../assets/fonts/Besley-400.ttf"),
        include_bytes!("../assets/fonts/Besley-500.ttf"),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts.map(Cow::Borrowed).to_vec()) {
        eprintln!("fonts: {error}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Mic,
    Close,
    Check,
    Down,
    Copy,
    Warn,
    Clock,
    Stop,
    Shrink,
    Search,
    Home,
    Chat,
    Folder,
    Trash,
    Gear,
    Plus,
    Side,
    Left,
    More,
    Doc,
    People,
    Calendar,
    Arrow,
    Lock,
    Pen,
    Globe,
    Book,
    Speaker,
    Link,
    Plug,
    Play,
    Download,
    /// Sound that's recorded.
    Wave,
    /// A summary.
    Points,
    /// Something to do.
    Task,
    Again,
    Good,
    Bad,
}

macro_rules! drawn {
    ($shape:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="black" "#,
            r#"stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">"#,
            $shape,
            "</svg>"
        )
    };
}

impl Icon {
    fn drawing(self) -> &'static str {
        match self {
            Self::Mic => drawn!(
                r#"<rect x="5.75" y="1.75" width="4.5" height="7.5" rx="2.25"/><path d="M3.25 7.5a4.75 4.75 0 0 0 9.5 0M8 12.25v2"/>"#
            ),
            Self::Speaker => drawn!(
                r#"<path d="M2.25 6.25v3.5h2.25L8 12.75v-9.5L4.5 6.25zM10.5 6a2.75 2.75 0 0 1 0 4M12.25 4a5.5 5.5 0 0 1 0 8"/>"#
            ),
            Self::Close => drawn!(r#"<path d="m4 4 8 8M12 4l-8 8"/>"#),
            Self::Check => drawn!(r#"<path d="m3 8.5 3.25 3.25L13 4.75"/>"#),
            Self::Down => drawn!(r#"<path d="m4.5 6.25 3.5 3.5 3.5-3.5"/>"#),
            Self::Copy => drawn!(
                r#"<rect x="5.5" y="5.5" width="8" height="8" rx="1.5"/><path d="M10.5 5.5v-2a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2"/>"#
            ),
            Self::Warn => drawn!(r#"<path d="M8 2.5 14 13H2zM8 6.5V9.5M8 11.25v.01"/>"#),
            Self::Stop => drawn!(r#"<rect x="4" y="4" width="8" height="8" rx="1.5" fill="black"/>"#),
            Self::Shrink => {
                drawn!(r#"<path d="M9.5 6.5l4-4M9.5 3v3.5H13M6.5 9.5l-4 4M6.5 13V9.5H3"/>"#)
            }
            Self::Search => drawn!(r#"<circle cx="7" cy="7" r="4.25"/><path d="m10.25 10.25 3.25 3.25"/>"#),
            Self::Home => drawn!(r#"<path d="M2.5 7 8 2.5 13.5 7v6a.5.5 0 0 1-.5.5H10V9.5H6v4H3a.5.5 0 0 1-.5-.5z"/>"#),
            Self::Chat => drawn!(
                r#"<path d="M2.5 4.5a1.5 1.5 0 0 1 1.5-1.5h8a1.5 1.5 0 0 1 1.5 1.5v5A1.5 1.5 0 0 1 12 11H7l-3 2.5V11a1.5 1.5 0 0 1-1.5-1.5z"/>"#
            ),
            Self::Folder => drawn!(
                r#"<path d="M2 4.5A1 1 0 0 1 3 3.5h3L7.5 5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/>"#
            ),
            Self::Trash => {
                drawn!(r#"<path d="M2.75 4.25h10.5M6 4V2.5h4V4M4 4.25l.6 8.8h6.8l.6-8.8M6.75 6.75v4M9.25 6.75v4"/>"#)
            }
            Self::Gear => drawn!(
                r#"<circle cx="8" cy="8" r="2"/><path d="M6.68 3.7L6.92 1.89L9.08 1.89L9.32 3.7A4.5 4.5 0 0 1 11.07 4.71L12.75 4.01L13.83 5.88L12.38 6.99A4.5 4.5 0 0 1 12.38 9.01L13.83 10.12L12.75 11.99L11.07 11.29A4.5 4.5 0 0 1 9.32 12.3L9.08 14.11L6.92 14.11L6.68 12.3A4.5 4.5 0 0 1 4.93 11.29L3.25 11.99L2.17 10.12L3.62 9.01A4.5 4.5 0 0 1 3.62 6.99L2.17 5.88L3.25 4.01L4.93 4.71A4.5 4.5 0 0 1 6.68 3.7z"/>"#
            ),
            Self::Plus => drawn!(r#"<path d="M8 3v10M3 8h10"/>"#),
            Self::Side => drawn!(r#"<rect x="2" y="3" width="12" height="10" rx="1.5"/><path d="M6 3v10"/>"#),
            Self::Left => drawn!(r#"<path d="m9.75 4.5-3.5 3.5 3.5 3.5"/>"#),
            Self::More => drawn!(r#"<path stroke-width="2.2" d="M3.5 8h.01M8 8h.01M12.5 8h.01"/>"#),
            Self::Doc => drawn!(r#"<path d="M4 2.5h5l3 3v8H4zM9 2.5v3h3M6 8.5h4M6 11h3"/>"#),
            Self::People => drawn!(
                r#"<circle cx="6" cy="5.5" r="2.25"/><path d="M2 13c0-2.2 1.8-3.75 4-3.75S10 10.8 10 13M10.5 3.5a2.2 2.2 0 0 1 0 4.1M11.75 9.5c1.4.5 2.25 1.8 2.25 3.5"/>"#
            ),
            Self::Calendar => drawn!(
                r#"<rect x="2.5" y="3.5" width="11" height="10" rx="1.5"/><path d="M2.5 6.5h11M5.5 2v3M10.5 2v3"/>"#
            ),
            Self::Arrow => drawn!(r#"<path d="M8 13V3.5M4 7.25 8 3.25l4 4"/>"#),
            Self::Lock => drawn!(
                r#"<rect x="3.5" y="7" width="9" height="6.5" rx="1.5"/><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2"/>"#
            ),
            Self::Pen => drawn!(r#"<path d="m3 13 .6-2.6L10.8 3.2a1.4 1.4 0 0 1 2 2L5.6 12.4z"/>"#),
            Self::Globe => drawn!(
                r#"<circle cx="8" cy="8" r="5.75"/><path d="M2.25 8h11.5M8 2.25c4 3.5 4 8 0 11.5M8 2.25c-4 3.5-4 8 0 11.5"/>"#
            ),
            Self::Book => drawn!(
                r#"<path d="M8 4.25C6.75 3.25 5 2.75 2.25 2.75v9.5c2.75 0 4.5.5 5.75 1.5 1.25-1 3-1.5 5.75-1.5v-9.5C11 2.75 9.25 3.25 8 4.25zM8 4.25v9.5"/>"#
            ),
            Self::Plug => drawn!(r#"<path d="M6 2v3M10 2v3M4 5h8v2.5a4 4 0 0 1-8 0zM8 11.5V14"/>"#),
            Self::Play => drawn!(r#"<path d="M5 3.25v9.5L12.5 8z" fill="black"/>"#),
            Self::Link => drawn!(
                r#"<path d="M7 9a2.75 2.75 0 0 0 4 .3l2-2a2.75 2.75 0 0 0-3.9-3.9l-1 1M9 7a2.75 2.75 0 0 0-4-.3l-2 2a2.75 2.75 0 0 0 3.9 3.9l1-1"/>"#
            ),
            Self::Download => drawn!(r#"<path d="M8 2.5v7.25M4.75 6.75 8 10l3.25-3.25M2.75 13.25h10.5"/>"#),
            Self::Wave => drawn!(r#"<path d="M2.25 6.75v2.5M5.125 4.5v7M8 2.25v11.5M10.875 5v6M13.75 6.75v2.5"/>"#),
            Self::Points => drawn!(r#"<path d="M6 4h7.5M6 8h7.5M6 12h4.5M2.75 4h.01M2.75 8h.01M2.75 12h.01"/>"#),
            Self::Task => drawn!(r#"<circle cx="8" cy="8" r="5.5"/><path d="m5.6 8.2 1.7 1.7 3.2-3.5"/>"#),
            Self::Again => drawn!(r#"<path d="M13.25 8A5.25 5.25 0 1 1 11.7 4.3L13.25 5.75M13.25 2.5v3.25H10"/>"#),
            Self::Good => drawn!(
                r#"<path d="M5 7.25v6H2.75v-6zM5 7.25 7.75 2.5c1.1 0 1.75.8 1.6 1.8L9 6.5h3a1.25 1.25 0 0 1 1.2 1.5l-.9 4.2a1.3 1.3 0 0 1-1.25 1.05H5"/>"#
            ),
            Self::Bad => drawn!(
                r#"<path d="M5 8.75v-6H2.75v6zM5 8.75l2.75 4.75c1.1 0 1.75-.8 1.6-1.8L9 9.5h3A1.25 1.25 0 0 0 13.2 8l-.9-4.2a1.3 1.3 0 0 0-1.25-1.05H5"/>"#
            ),
            Self::Clock => drawn!(r#"<circle cx="8" cy="8" r="5.75"/><path d="M8 4.75V8l2.25 1.5"/>"#),
        }
    }
}

pub fn icon(icon: Icon, size: f32, colour: impl Into<Shade>) -> Svg {
    svg().data(icon.drawing().as_bytes()).size(px(size)).flex_none().text_color(rgb(colour))
}

/// The logo of another app, where it's that app that's meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Logo {
    Claude,
    ClaudeCode,
    Codex,
    Cursor,
    Meet,
    Slack,
    WhatsApp,
}

impl Logo {
    /// The app a call was in; none for a browser, where the site isn't known.
    pub fn of(place: CallPlace) -> Option<Self> {
        match place {
            CallPlace::WhatsApp => Some(Self::WhatsApp),
            CallPlace::Meet => Some(Self::Meet),
            CallPlace::Slack => Some(Self::Slack),
            CallPlace::Browser => None,
        }
    }
}

/// Claude's own colour, the same in both looks.
const CLAUDE: u32 = 0xd97757;

/// A logo in its own colours.
pub fn logo(logo: Logo, size: f32) -> AnyElement {
    macro_rules! drawing {
        ($name:literal) => {
            include_bytes!(concat!("../assets/logos/", $name, ".svg"))
        };
    }
    // kept, so each is drawn once
    macro_rules! coloured {
        ($name:literal) => {{
            static IMAGE: LazyLock<Arc<Image>> =
                LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Svg, drawing!($name).to_vec())));
            img(IMAGE.clone()).size(px(size)).flex_none().into_any_element()
        }};
    }
    let plain = |drawing: &'static [u8], colour: Rgba| {
        svg().data(drawing).size(px(size)).flex_none().text_color(colour).into_any_element()
    };
    match logo {
        Logo::Claude => plain(drawing!("claude"), rgb(CLAUDE)),
        Logo::ClaudeCode => plain(drawing!("claude-code"), rgb(CLAUDE)),
        // black on light, white on dark, as its makers have it
        Logo::Cursor => plain(drawing!("cursor"), rgb(INK)),
        Logo::Codex => coloured!("codex"),
        Logo::Meet => coloured!("google-meet"),
        Logo::Slack => coloured!("slack"),
        Logo::WhatsApp => coloured!("whatsapp"),
    }
}

/// Dark, with a thin light edge and a thin dark one around it, so it stands out on any background.
pub fn dark(radius: f32) -> Div {
    let edge = BoxShadow {
        color: rgba(0x00000080).into(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(1.),
        inset: false,
    };
    div()
        .relative()
        .flex()
        .rounded(px(radius))
        .bg(rgb(DARK))
        .border_1()
        .border_color(rgba(0xd5d5d24d))
        .shadow(vec![edge])
        .text_color(rgb(LIGHT))
}

/// A light button with a word on it, for dark places.
pub fn light_button(id: &'static str, label: &'static str, height: f32) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .h(px(height))
        .px(px(if height < 24. { 8. } else { 12. }))
        .rounded_full()
        .bg(rgb(BUTTON))
        .hover(|style| style.bg(rgb(0xffffff)))
        .text_color(rgb(DARK))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .child(label)
}

/// A round button with only an icon, for dark places. `light` fills it in.
pub fn round_button(id: &'static str, shape: Icon, size: f32, light: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .when(light, |d| d.bg(rgb(BUTTON)).hover(|style| style.bg(rgb(0xffffff))))
        .when(!light, |d| d.hover(|style| style.bg(rgba(0xffffff1f))))
        .child(icon(shape, 14., if light { DARK } else { 0xd5d5d2 }))
}

/// While something is being worked on, a light runs along the bars once in this many seconds.
const SWEEP: f32 = 2.0;

/// How brightly bar `n` of `count` is lit by the light running along them, `at` seconds in: 0 to 1.
pub fn lit(n: usize, count: usize, at: f32) -> f32 {
    let turn = at / SWEEP - n as f32 / (count as f32 * 1.5);
    (0.5 + 0.5 * (turn * std::f32::consts::TAU).sin()).powi(2)
}

/// Bars of these heights and colours.
pub fn bars(bars: impl IntoIterator<Item = (f32, Rgba)>) -> Div {
    let bar = |(height, colour)| div().w(px(2.)).h(px(height)).rounded(px(1.)).bg(colour);
    div().flex().flex_none().items_center().gap(px(2.)).h(px(16.)).children(bars.into_iter().map(bar))
}

/// Loudpaper's own sign, the face, in one colour.
pub fn mark(size: f32, colour: impl Into<Shade>) -> Svg {
    svg().data(include_bytes!("../icon/loudpaper/menubar.svg")).size(px(size)).flex_none().text_color(rgb(colour))
}

/// The app's icon as it is in the Dock, without the margin around it.
pub fn app_icon(size: f32) -> AnyElement {
    static IMAGE: LazyLock<Arc<Image>> = LazyLock::new(|| {
        Arc::new(Image::from_bytes(ImageFormat::Svg, include_bytes!("../icon/loudpaper/app.svg").to_vec()))
    });
    img(IMAGE.clone()).size(px(size)).flex_none().into_any_element()
}

thread_local! {
    /// What's drawn now is under something open over it: Tab passes it by.
    static BEHIND: Cell<bool> = const { Cell::new(false) };
}

/// Says whether what's made from now on is under something open over it.
pub fn behind(is: bool) {
    BEHIND.set(is);
}

/// The ring around what Tab has come to.
fn ring() -> Vec<BoxShadow> {
    // inside its edge: one outside would be cut off by what scrolls, and shows through what's see-through
    vec![BoxShadow {
        color: rgb(CLAY).into(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(2.),
        inset: true,
    }]
}

/// Something to click in an ordinary window, as the system's own are: Tab goes to it, Space and Return press it, and a
/// click leaves the caret in the field it was in. The pointer stays an arrow; a hand is for links.
pub trait Press: Sized {
    fn press(self) -> Self;
}

impl<E: StatefulInteractiveElement> Press for E {
    fn press(self) -> Self {
        self.role(Role::Button)
            .tab_index(0)
            .tab_stop(!BEHIND.get())
            .focus_visible(|style| style.shadow(ring()))
            .active(|style| style.opacity(0.75))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
    }
}

/// A button on a light window: filled in with ink, or soft.
pub fn button(id: &'static str, label: &'static str, main: bool) -> Stateful<Div> {
    let (fill, ink, pointed) = if main {
        (rgb(INK).into(), rgb(PAGE).into(), rgb(INK_BODY).into())
    } else {
        (rgba(SOFTER).into(), rgb(INK).into(), rgba(CHOSEN).into())
    };
    filled_button(id, label, main, fill, ink, pointed)
}

/// A button with its colours given here: gpui stops the app if the colour under the pointer is set a second time.
fn filled_button(
    id: &'static str,
    label: &'static str,
    main: bool,
    fill: Hsla,
    ink: Hsla,
    pointed: Hsla,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(if main { 32. } else { 28. }))
        .px(px(12.))
        .rounded_full()
        .bg(fill)
        .text_color(ink)
        .hover(move |style| style.bg(pointed))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        // pressed, it answers at once
        .active(|style| style.opacity(0.75))
        .press()
        .aria_label(label)
        .child(label)
}

/// The red one, for what ends or throws away something.
pub fn red_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    filled_button(id, label, true, rgb(RED_FILL).into(), rgb(0xffffff).into(), rgb(RED_PRESSED).into())
}

/// On or off.
pub fn switch(id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    let id = id.into();
    let name = SharedString::from(id.to_string());
    div()
        .id(id)
        .flex_none()
        .rounded_full()
        .press()
        .role(Role::Switch)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .child(Knob { name, on })
}

/// The knob of a switch, which slides across as it's turned on or off.
#[derive(IntoElement)]
struct Knob {
    name: SharedString,
    on: bool,
}

/// How long it takes, in milliseconds.
const SWITCHES: u64 = 160;

impl RenderOnce for Knob {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let to = f32::from(self.on);
        let slid = window.use_keyed_state(self.name, cx, |_, _| Glide::at(to));
        let glide = slid.update(cx, |glide, _| {
            if glide.to() != to {
                glide.go(to, SWITCHES, Ease::InOut);
            }
            *glide
        });
        if glide.moves() {
            window.request_animation_frame();
        }
        let at = glide.now();
        let knob = |colour: Rgba| div().absolute().inset_0().rounded_full().bg(colour);
        div()
            .relative()
            .w(px(34.))
            .h(px(20.))
            .rounded_full()
            .bg(rgb(SWITCH_OFF))
            .child(knob(rgb(SWITCH_ON)).opacity(at))
            .child(
                div().absolute().top(px(2.)).left(px(mix(2., 16., at))).size(px(16.)).rounded_full().bg(rgb(0xffffff)),
            )
    }
}

/// A key of the keyboard.
pub fn key(label: &'static str) -> Div {
    div()
        .flex_none()
        .px(px(7.))
        .py(px(2.))
        .rounded(px(6.))
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgba(LINE))
        .text_size(px(12.))
        .text_color(rgb(INK))
        .child(label)
}

/// A round button with only an icon, on a light window.
pub fn quiet_button(id: &'static str, shape: Icon, size: f32) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .hover(|style| style.bg(rgba(SOFT)))
        .press()
        .child(icon(shape, 14., INK_BODY))
}

/// The shadow under a light box.
pub fn lifted(down: f32, blur: f32, colour: u32) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: rgba(colour).into(),
        offset: point(px(0.), px(down)),
        blur_radius: px(blur),
        spread_radius: px(-8.),
        inset: false,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// gpui stops the app when the look under the pointer is set twice, and this one is only drawn as a call ends.
    #[test]
    fn every_button_can_be_made() {
        let _ = (button("a", "Keep going", false), button("b", "Start", true), red_button("c", "Move to Trash"));
        let _ = (red_button("d", "Stop notes"), light_button("e", "Stop", 20.), quiet_button("f", Icon::Close, 28.));
        let _ = (round_button("g", Icon::Close, 28., true), round_button("h", Icon::Close, 28., false));
    }

    #[test]
    fn the_light_runs_from_the_first_bar_to_the_last() {
        for count in [4, 11] {
            let brightest =
                |at: f32| (0..count).max_by(|a, b| lit(*a, count, at).total_cmp(&lit(*b, count, at))).unwrap_or(0);
            let from = SWEEP / 4.;
            assert_eq!(brightest(from), 0);
            let passes: Vec<usize> = (0..6).map(|step| brightest(from + step as f32 * SWEEP / 10.)).collect();
            assert!(passes.is_sorted() && passes[5] >= count / 2, "{passes:?}");
            for n in 0..count {
                assert!((lit(n, count, 0.3) - lit(n, count, 0.3 + SWEEP)).abs() < 1e-3, "over and over");
            }
        }
    }
}
