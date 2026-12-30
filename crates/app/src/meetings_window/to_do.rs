//! To dos on Home: what they said they'd do in the last two weeks' meetings, and what they add themselves. Short: three
//! show, a click brings the rest. Theirs, and which of the meetings' are done, are lines of a small text file beside the
//! settings, only on this Mac.

use super::{
    MeetingsWindow,
    notes::{Meeting, When},
    parts::{quiet, still},
};
use crate::{
    look::{CARD, CLAY, INK_BODY, INK_QUIET, Icon, LINE, SOFTER, icon, rgb, rgba},
    motion::{Ease, Glide},
    settings,
};
use gpui::{AnyElement, Context, Div, FontWeight, SharedString, Window, div, prelude::*, px};
use std::{
    fs, io,
    path::PathBuf,
    time::{Duration, Instant},
};

const FILE: &str = "To do.txt";
/// How many show until they ask for the rest.
const SHOWN: usize = 3;
/// How long after a meeting, in days, what was said in it is still to do.
const DAYS: i64 = 14;
/// The most of the meetings' done ones remembered: far more than two weeks have.
const REMEMBERED: usize = 300;
/// A ticked one stays for a moment, so the tick is seen, then folds away.
const STAYS: Duration = Duration::from_millis(500);
const FOLDS: Duration = Duration::from_millis(240);
/// How long it can be put back.
const UNDO_FOR: Duration = Duration::from_secs(6);
const OPENS: u64 = 240;
/// The most a line takes, two of text and the space around them.
const LINE_HIGH: f32 = 58.;
pub(super) const LONGEST: usize = 200;

#[derive(Clone, Debug)]
struct Item {
    text: String,
    /// The meeting it's from: its file's name, which stays when it's renamed or moved. None for their own.
    meeting: Option<String>,
    /// Ticked a moment ago.
    done: Option<Instant>,
}

impl Item {
    fn is(&self, other: &Item) -> bool {
        self.text == other.text && self.meeting == other.meeting
    }

    /// 1 while it's there, down to 0 as it folds away.
    fn there(&self) -> f32 {
        let folding = self.done.map(|at| at.elapsed().saturating_sub(STAYS));
        1. - folding.map_or(0., |for_| (for_.as_secs_f32() / FOLDS.as_secs_f32()).min(1.))
    }
}

pub(super) struct ToDo {
    /// Those to do, and those just ticked.
    items: Vec<Item>,
    /// Their own, newest first, and the meetings' that are done, as in the file.
    own: Vec<String>,
    done: Vec<(String, String)>,
    /// The last one ticked, to put back.
    undo: Option<(Item, usize, Instant)>,
    /// All of them show.
    open: Glide,
}

/// Their own to do, and the meetings' done ones: "- [ ] Call Dev", "- [x] Meeting 2026-12-16 11.05: Send the deck".
fn parse(text: &str) -> (Vec<String>, Vec<(String, String)>) {
    let own = text.lines().filter_map(|line| line.strip_prefix("- [ ] ")).map(|text| text.trim().to_string());
    let done = text.lines().filter_map(|line| {
        let (meeting, text) = line.strip_prefix("- [x] ")?.split_once(": ")?;
        Some((meeting.to_string(), text.trim().to_string()))
    });
    (own.filter(|text| !text.is_empty()).collect(), done.collect())
}

fn to_text(own: &[String], done: &[(String, String)]) -> String {
    let own = own.iter().map(|text| format!("- [ ] {text}\n"));
    own.chain(done.iter().map(|(meeting, text)| format!("- [x] {meeting}: {text}\n"))).collect()
}

fn stem(meeting: &Meeting) -> String {
    meeting.path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// "You", in the languages a summary is written in.
pub(super) fn is_you(who: &str) -> bool {
    matches!(who.to_lowercase().as_str(), "you" | "আপনি" | "आप" | "aap" | "apni")
}

/// What they said they'd do in these meetings and haven't ticked, the newest meeting's first.
fn from_meetings(meetings: &[Meeting], done: &[(String, String)], now: i64) -> Vec<Item> {
    let recent = meetings.iter().filter(|meeting| now - meeting.at().minutes() <= DAYS * 24 * 60);
    recent
        .flat_map(|meeting| {
            let steps = meeting.next_steps().into_iter().filter(|(who, _)| is_you(who));
            steps.map(|(_, text)| Item { text, meeting: Some(stem(meeting)), done: None })
        })
        .filter(|item| !done.iter().any(|(of, text)| Some(of) == item.meeting.as_ref() && *text == item.text))
        .collect()
}

impl ToDo {
    pub fn new() -> Self {
        Self { items: Vec::new(), own: Vec::new(), done: Vec::new(), undo: None, open: Glide::at(0.) }
    }

    pub fn read(&mut self, meetings: &[Meeting]) {
        let text = settings::beside(FILE).and_then(|path| fs::read(path).ok());
        (self.own, self.done) = parse(&String::from_utf8_lossy(&text.unwrap_or_default()));
        let now = When::now().map_or(i64::MAX, When::minutes);
        let own = self.own.iter().map(|text| Item { text: text.clone(), meeting: None, done: None });
        self.items = own.chain(from_meetings(meetings, &self.done, now)).collect();
    }

    fn save(&mut self) -> io::Result<()> {
        let extra = self.done.len().saturating_sub(REMEMBERED);
        self.done.drain(..extra);
        let path = settings::beside(FILE).ok_or_else(|| io::Error::other("no folder for it"))?;
        // one that's there but can't be read was read as empty: written over, everything in it would be lost
        if fs::read(&path).is_err_and(|error| error.kind() != io::ErrorKind::NotFound) {
            return Err(io::Error::other(format!("{} can't be read, so it isn't written over", path.display())));
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // written whole, then swapped in, so a crash never leaves half a file
        let new = path.with_extension("new");
        fs::write(&new, to_text(&self.own, &self.done))?;
        fs::rename(new, path)
    }

    fn add(&mut self, text: &str) -> bool {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || self.own.contains(&text) {
            return false;
        }
        self.own.insert(0, text.clone());
        self.items.insert(0, Item { text, meeting: None, done: None });
        self.undo = None;
        true
    }

    fn tick(&mut self, n: usize) {
        let Some(item) = self.items.get_mut(n).filter(|item| item.done.is_none()) else { return };
        let before = item.clone();
        item.done = Some(Instant::now());
        let mut place = 0;
        match &before.meeting {
            Some(meeting) => self.done.push((meeting.clone(), before.text.clone())),
            None => {
                place = self.own.iter().position(|text| *text == before.text).unwrap_or_default();
                self.own.retain(|text| *text != before.text);
            }
        }
        self.undo = Some((before, place, Instant::now()));
    }

    fn put_back(&mut self) {
        let Some((item, place, _)) = self.undo.take() else { return };
        match &item.meeting {
            Some(meeting) => self.done.retain(|(of, text)| of != meeting || *text != item.text),
            None => self.own.insert(place.min(self.own.len()), item.text.clone()),
        }
        match self.items.iter_mut().find(|other| other.is(&item)) {
            Some(there) => there.done = None,
            None => self.items.insert(place.min(self.items.len()), item),
        }
    }

    /// Lets go of those that have folded away, and of what can't be put back any more. Whether anything did.
    pub fn sweep(&mut self) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.there() > 0.);
        let late = self.undo.take_if(|(_, _, at)| at.elapsed() >= UNDO_FOR).is_some();
        late || self.items.len() != before
    }

    pub fn moves(&self) -> bool {
        self.open.moves() || self.items.iter().any(|item| item.done.is_some_and(|at| at.elapsed() >= STAYS))
    }
}

impl MeetingsWindow {
    fn keep_to_dos(&mut self, cx: &mut Context<Self>) {
        self.problem = self.to_do.save().err().map(|error| format!("Couldn’t save it: {error}"));
        cx.notify();
    }

    /// What's typed in the last line, put on the list; the cursor stays for another.
    pub(super) fn add_to_do(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.new_to_do.read(cx).text().to_string();
        let added = self.to_do.add(&typed);
        self.new_to_do.update(cx, |field, cx| field.clear(window, cx));
        if added {
            self.keep_to_dos(cx);
        }
    }

    pub(super) fn to_dos(&self, cx: &mut Context<Self>) -> Div {
        let to_do = &self.to_do;
        let out = to_do.open.now();
        let more = to_do.items.len().saturating_sub(SHOWN);
        let (says, undoes) = match () {
            () if to_do.undo.is_some() => (Some("Undo".to_string()), true),
            () if more == 0 => (None, false),
            () if to_do.open.to() > 0. => (Some("Show less".into()), false),
            () => (Some(format!("{more} more")), false),
        };
        let says = says.map(|says| {
            still(div().id("more-to-do")).cursor_pointer().text_color(rgb(INK_QUIET)).child(says).on_click(cx.listener(
                move |this, _, _, cx| {
                    if undoes {
                        this.to_do.put_back();
                        return this.keep_to_dos(cx);
                    }
                    let to = if this.to_do.open.to() > 0. { 0. } else { 1. };
                    this.to_do.open.go(to, OPENS, Ease::InOut);
                    cx.notify();
                },
            ))
        });
        let head = div()
            .flex()
            .justify_between()
            .px(px(10.))
            .pb(px(6.))
            .text_size(px(13.))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(INK_BODY)).child("To do"))
            .children(says);
        let line = |(n, item)| self.to_do_line(n, item, cx);
        let mut lines: Vec<AnyElement> = to_do.items.iter().enumerate().map(line).collect();
        let rest = lines.split_off(lines.len().min(SHOWN));
        // the rest fold out from under the first; all the way out, they take the height they take
        let rest = (out > 0. && !rest.is_empty()).then(|| {
            let high = LINE_HIGH * rest.len() as f32 * out;
            let folds = out < 1.;
            div().flex().flex_col().children(rest).when(folds, |d| d.max_h(px(high)).overflow_hidden().opacity(out))
        });
        let plus = div().flex().flex_none().justify_center().w(px(18.)).child(icon(Icon::Plus, 12., INK_QUIET));
        let add = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(36.))
            .px(px(12.))
            .child(plus)
            .child(div().flex().flex_1().min_w_0().child(self.new_to_do.clone()))
            .on_key_down(cx.listener(|this, event, window, cx| this.adding_key(event, window, cx)));
        let card = div()
            .flex()
            .flex_col()
            .p(px(5.))
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgba(LINE))
            .rounded(px(16.))
            .children(lines)
            .children(rest)
            .child(add);
        div().flex().flex_col().child(head).child(card)
    }

    fn to_do_line(&self, n: usize, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let done = item.done.is_some();
        let there = item.there();
        let circle = div().flex().flex_none().items_center().justify_center().size(px(18.)).rounded_full();
        let circle = match done {
            true => circle.bg(rgb(CLAY)).child(icon(Icon::Check, 11., CARD)),
            false => circle.border_1().border_color(rgb(INK_QUIET)),
        };
        let from = item.meeting.as_ref().and_then(|of| self.meetings.iter().find(|meeting| stem(meeting) == *of));
        let from = from.map(|meeting| {
            let path: PathBuf = meeting.path.clone();
            still(quiet(meeting.title()).id(("to-do-from", n)))
                .flex_none()
                .max_w(px(170.))
                .truncate()
                .text_size(px(13.))
                .cursor_pointer()
                .hover(|style| style.text_color(rgb(CLAY)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // else it would be ticked too
                    cx.stop_propagation();
                    this.show(&path, window, cx);
                }))
        });
        let text = div().flex_1().min_w_0().line_clamp(2).child(SharedString::from(item.text.clone()));
        still(div().id(("to-do", n)))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(11.))
            .cursor_pointer()
            .hover(|style| style.bg(rgba(SOFTER)))
            .when(there < 1., |d| d.max_h(px(LINE_HIGH * there)).py(px(8. * there)).overflow_hidden().opacity(there))
            .child(circle)
            .child(text.when(done, |d| d.text_color(rgb(INK_QUIET)).line_through()))
            .children(from)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.to_do.tick(n);
                this.keep_to_dos(cx);
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(day: u32, summary: &str) -> Meeting {
        let dir = std::env::temp_dir().join(format!("loudpaper-to-do-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("Meeting 2026-12-{day:02} 10.00.md"));
        fs::write(&path, "**You** · 0:03\nHi.\n").unwrap();
        fs::write(voice_notes::meeting::summary_path(&path), summary).unwrap();
        Meeting::read(&path, None)
    }

    #[test]
    fn what_they_said_they_would_do_is_there_until_ticked() {
        let steps =
            "## Price\n- Up\n## Next steps\n- **You:** send the deck\n- **Ana:** new photos\n- **You:** call Dev";
        let meetings = [held(20, steps), held(1, steps)];
        let now = When::from_name("Meeting 2026-12-22 09.00").unwrap().minutes();
        let texts = |items: &[Item]| items.iter().map(|item| item.text.clone()).collect::<Vec<_>>();
        // not Ana's, nor those of three weeks ago
        assert_eq!(texts(&from_meetings(&meetings, &[], now)), ["Send the deck", "Call Dev"]);

        let mut to_do = ToDo::new();
        to_do.items = from_meetings(&meetings, &[], now);
        assert!(to_do.add("  Book   the room ") && !to_do.add("Book the room") && !to_do.add(" "));
        to_do.tick(1);
        assert_eq!(texts(&from_meetings(&meetings, &to_do.done, now)), ["Call Dev"]);
        to_do.put_back();
        assert_eq!(from_meetings(&meetings, &to_do.done, now).len(), 2);
        assert!(to_do.items.iter().all(|item| item.done.is_none()));
        // their own go from the file once done
        to_do.tick(0);
        assert!(to_do.own.is_empty());
        to_do.tick(0);
        to_do.put_back();
        assert_eq!(to_do.own, ["Book the room"], "ticked twice, it's put back once");
    }

    #[test]
    fn the_file_reads_back_as_it_was_written() {
        let own = vec!["Call Dev: today".to_string(), "Book the room".into()];
        let done = vec![("Meeting 2026-12-16 11.05".to_string(), "Send the deck: both".to_string())];
        assert_eq!(parse(&to_text(&own, &done)), (own, done));
        assert_eq!(parse("a note of mine\n- [ ] \n"), (Vec::new(), Vec::new()));
    }
}
