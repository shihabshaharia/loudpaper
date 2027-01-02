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
    /// Calls.
    Video,
    /// AI, whoever's.
    Sparkles,
}

// Lucide's, but for Stop: https://lucide.dev, version 0.563.0, ISC and MIT (licenses/lucide-ISC.txt). A little thinner
// than they come, to go with the letters.
macro_rules! drawn {
    ($shape:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" "#,
            r#"stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">"#,
            $shape,
            "</svg>"
        )
    };
}

impl Icon {
    fn drawing(self) -> &'static str {
        match self {
            Self::Mic => drawn!(
                r#"<path d="M12 19v3"/><path d="M19 10v2a7 7 0 0 1-14 0v-2"/><rect x="9" y="2" width="6" height="13" rx="3"/>"#
            ),
            Self::Close => drawn!(r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#),
            Self::Check => drawn!(r#"<path d="M20 6 9 17l-5-5"/>"#),
            Self::Down => drawn!(r#"<path d="m6 9 6 6 6-6"/>"#),
            Self::Copy => drawn!(
                r#"<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>"#
            ),
            Self::Warn => drawn!(
                r#"<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/>"#
            ),
            Self::Clock => drawn!(r#"<path d="M12 6v6l4 2"/><circle cx="12" cy="12" r="10"/>"#),
            Self::Shrink => {
                drawn!(r#"<path d="m14 10 7-7"/><path d="M20 10h-6V4"/><path d="m3 21 7-7"/><path d="M4 14h6v6"/>"#)
            }
            Self::Search => drawn!(r#"<path d="m21 21-4.34-4.34"/><circle cx="11" cy="11" r="8"/>"#),
            Self::Home => drawn!(
                r#"<path d="M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8"/><path d="M3 10a2 2 0 0 1 .709-1.528l7-6a2 2 0 0 1 2.582 0l7 6A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#
            ),
            Self::Chat => drawn!(
                r#"<path d="M2.992 16.342a2 2 0 0 1 .094 1.167l-1.065 3.29a1 1 0 0 0 1.236 1.168l3.413-.998a2 2 0 0 1 1.099.092 10 10 0 1 0-4.777-4.719"/>"#
            ),
            Self::Folder => drawn!(
                r#"<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>"#
            ),
            Self::Trash => drawn!(
                r#"<path d="M10 11v6"/><path d="M14 11v6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M3 6h18"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>"#
            ),
            Self::Gear => drawn!(
                r#"<path d="M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915"/><circle cx="12" cy="12" r="3"/>"#
            ),
            Self::Plus => drawn!(r#"<path d="M5 12h14"/><path d="M12 5v14"/>"#),
            Self::Side => drawn!(r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M9 3v18"/>"#),
            Self::Left => drawn!(r#"<path d="m15 18-6-6 6-6"/>"#),
            Self::More => drawn!(
                r#"<circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/><circle cx="5" cy="12" r="1"/>"#
            ),
            Self::Doc => drawn!(
                r#"<path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"/><path d="M14 2v5a1 1 0 0 0 1 1h5"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/>"#
            ),
            Self::People => drawn!(
                r#"<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><path d="M16 3.128a4 4 0 0 1 0 7.744"/><path d="M22 21v-2a4 4 0 0 0-3-3.87"/><circle cx="9" cy="7" r="4"/>"#
            ),
            Self::Calendar => drawn!(
                r#"<path d="M8 2v4"/><path d="M16 2v4"/><rect width="18" height="18" x="3" y="4" rx="2"/><path d="M3 10h18"/>"#
            ),
            Self::Arrow => drawn!(r#"<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>"#),
            Self::Lock => drawn!(
                r#"<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>"#
            ),
            Self::Pen => drawn!(
                r#"<path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/>"#
            ),
            Self::Globe => drawn!(
                r#"<circle cx="12" cy="12" r="10"/><path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20"/><path d="M2 12h20"/>"#
            ),
            Self::Book => drawn!(
                r#"<path d="M4 19.5v-15A2.5 2.5 0 0 1 6.5 2H19a1 1 0 0 1 1 1v18a1 1 0 0 1-1 1H6.5a1 1 0 0 1 0-5H20"/><path d="m8 13 4-7 4 7"/><path d="M9.1 11h5.7"/>"#
            ),
            Self::Speaker => drawn!(
                r#"<path d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"/><path d="M16 9a5 5 0 0 1 0 6"/><path d="M19.364 18.364a9 9 0 0 0 0-12.728"/>"#
            ),
            Self::Link => drawn!(
                r#"<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>"#
            ),
            Self::Plug => drawn!(
                r#"<path d="M12 22v-5"/><path d="M15 8V2"/><path d="M17 8a1 1 0 0 1 1 1v4a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V9a1 1 0 0 1 1-1z"/><path d="M9 8V2"/>"#
            ),
            Self::Play => drawn!(
                r#"<path d="M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z" fill="black"/>"#
            ),
            Self::Download => drawn!(
                r#"<path d="M12 15V3"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="m7 10 5 5 5-5"/>"#
            ),
            Self::Wave => drawn!(
                r#"<path d="M2 10v3"/><path d="M6 6v11"/><path d="M10 3v18"/><path d="M14 8v7"/><path d="M18 5v13"/><path d="M22 10v3"/>"#
            ),
            Self::Points => drawn!(
                r#"<path d="M3 5h.01"/><path d="M3 12h.01"/><path d="M3 19h.01"/><path d="M8 5h13"/><path d="M8 12h13"/><path d="M8 19h13"/>"#
            ),
            Self::Task => drawn!(r#"<circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/>"#),
            Self::Again => {
                drawn!(r#"<path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/>"#)
            }
            Self::Good => drawn!(
                r#"<path d="M15 5.88 14 10h5.83a2 2 0 0 1 1.92 2.56l-2.33 8A2 2 0 0 1 17.5 22H4a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2h2.76a2 2 0 0 0 1.79-1.11L12 2a3.13 3.13 0 0 1 3 3.88Z"/><path d="M7 10v12"/>"#
            ),
            Self::Bad => drawn!(
                r#"<path d="M9 18.12 10 14H4.17a2 2 0 0 1-1.92-2.56l2.33-8A2 2 0 0 1 6.5 2H20a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-2.76a2 2 0 0 0-1.79 1.11L12 22a3.13 3.13 0 0 1-3-3.88Z"/><path d="M17 14V2"/>"#
            ),
            Self::Video => drawn!(
                r#"<path d="m16 13 5.223 3.482a.5.5 0 0 0 .777-.416V7.87a.5.5 0 0 0-.752-.432L16 10.5"/><rect x="2" y="6" width="14" height="12" rx="2"/>"#
            ),
            Self::Sparkles => drawn!(
                r#"<path d="M11.017 2.814a1 1 0 0 1 1.966 0l1.051 5.558a2 2 0 0 0 1.594 1.594l5.558 1.051a1 1 0 0 1 0 1.966l-5.558 1.051a2 2 0 0 0-1.594 1.594l-1.051 5.558a1 1 0 0 1-1.966 0l-1.051-5.558a2 2 0 0 0-1.594-1.594l-5.558-1.051a1 1 0 0 1 0-1.966l5.558-1.051a2 2 0 0 0 1.594-1.594z"/><path d="M20 2v4"/><path d="M22 4h-4"/><circle cx="4" cy="20" r="2"/>"#
            ),
            Self::Stop => drawn!(r#"<rect x="6" y="6" width="12" height="12" rx="2.25" fill="black"/>"#),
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
