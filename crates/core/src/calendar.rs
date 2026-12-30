// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! What's coming up in the person's calendar, and the link its call is joined with.

use crate::calls::CallApp;

/// Times are minutes since 1970 on the computer's own clock, as meetings are named by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub title: String,
    pub start: i64,
    pub end: i64,
    /// Where its call is joined.
    pub link: Option<String>,
    /// The names of the others invited, as the calendar has them, for the notes to spell them right.
    pub people: Vec<String>,
}

const DAY: i64 = 24 * 60;
/// How long after a meeting started its reminder still shows: for a Mac that was asleep, or an app just opened.
pub const REMIND_LATE: i64 = 5;
/// How long before it starts an event can be joined from the list.
const JOIN_BEFORE: i64 = 15;

impl Event {
    pub fn is_on(&self, now: i64) -> bool {
        self.start <= now && now < self.end
    }

    /// About to start, or going on.
    pub fn is_near(&self, now: i64) -> bool {
        self.start - now <= JOIN_BEFORE && now < self.end.max(self.start + 1)
    }

    /// Where its call is held, by its link, as people call it.
    pub fn place(&self) -> Option<&'static str> {
        const PLACES: [(&str, &str); 6] = [
            ("meet.google.com", "Google Meet"),
            ("slack.com", "Slack"),
            ("whatsapp.com", "WhatsApp"),
            ("zoom.us", "Zoom"),
            ("teams.microsoft.com", "Teams"),
            ("teams.live.com", "Teams"),
        ];
        let link = self.link.as_ref()?.to_ascii_lowercase();
        let host = link.split("://").nth(1)?.split(['/', '?', '#']).next()?;
        let at = |place: &str| host == place || host.strip_suffix(place).is_some_and(|rest| rest.ends_with('.'));
        PLACES.iter().find(|(place, _)| at(place)).map(|(_, name)| *name)
    }

    /// Its call is held somewhere this call isn't: a WhatsApp call isn't the Google Meet one in the calendar. A browser
    /// may hold any of them.
    fn is_elsewhere(&self, call: CallApp) -> bool {
        let place = match call {
            CallApp::WhatsApp => "https://call.whatsapp.com/",
            CallApp::Slack => "https://app.slack.com/",
            CallApp::Chrome | CallApp::Arc | CallApp::Safari => return false,
        };
        self.link.as_ref().is_some_and(|link| !link.to_ascii_lowercase().starts_with(place))
    }
}

/// The next `most` events not over yet, soonest first. The same one in two calendars is there once, and one that takes a
/// day or more isn't a meeting.
pub fn coming_up(mut events: Vec<Event>, now: i64, most: usize) -> Vec<Event> {
    events.retain(|e| now < e.end.max(e.start + 1) && e.end - e.start < DAY);
    // of two that are the same, the one with a link first, and before that one that says whose account it's for
    let rank = |e: &Event| e.link.as_ref().map_or(2, |link| u8::from(!link.contains(ACCOUNT)));
    events.sort_by(|a, b| (a.start, a.end, &a.title, rank(a)).cmp(&(b.start, b.end, &b.title, rank(b))));
    events.dedup_by(|b, a| (a.start, a.end, &a.title) == (b.start, b.end, &b.title));
    events.truncate(most);
    events
}

/// The meeting to remind them of now, `before` minutes ahead of it: one with a call to join, about to start or just
/// started, and not reminded of yet, by its title and start.
pub fn to_remind<'a>(events: &'a [Event], now: i64, before: i64, reminded: &[(String, i64)]) -> Option<&'a Event> {
    events
        .iter()
        .filter(|e| e.link.is_some() && e.end - e.start < DAY)
        .filter(|e| e.start - before <= now && now < e.start + REMIND_LATE && now < e.end.max(e.start + 1))
        .filter(|e| !reminded.iter().any(|(title, start)| *title == e.title && *start == e.start))
        .min_by_key(|e| (e.start, e.end))
}

/// From how many minutes before a meeting, 15, it's counted down in the menu bar.
const COUNT_FROM: i64 = 15;

/// The next meeting to count down to, and what the menu bar says: "in 5 min", then "now" as it starts, for as long as
/// its reminder shows. One with a call to join or with others invited: not lunch, nor a whole day.
pub fn counting_down(events: &[Event], now: i64) -> Option<(&Event, String)> {
    let event = events
        .iter()
        .filter(|e| (e.link.is_some() || !e.people.is_empty()) && e.end - e.start < DAY)
        .filter(|e| e.start - now <= COUNT_FROM && now < e.start + REMIND_LATE && now < e.end.max(e.start + 1))
        // one still to come before one that has begun; of two at once, one that can be joined
        .min_by_key(|e| (e.start < now, (e.start - now).abs(), e.link.is_none()))?;
    let left = event.start - now;
    Some((event, if left > 0 { format!("in {left} min") } else { "now".into() }))
}

/// Notes started this many minutes before an event, 10, are taken in it.
const NOTES_BEFORE: i64 = 10;

/// The event notes started at `now` are taken in: going on, or starting within [`NOTES_BEFORE`] minutes. Of two, one
/// with a call to join, then the one starting nearest to now. `call` is the app a call is going on in: an event whose
/// call is held elsewhere isn't it.
pub fn taking_notes_in(events: &[Event], now: i64, call: Option<CallApp>) -> Option<&Event> {
    events
        .iter()
        .filter(|e| !call.is_some_and(|call| e.is_elsewhere(call)))
        .filter(|e| e.end - e.start < DAY && e.start - NOTES_BEFORE <= now && now < e.end.max(e.start + 1))
        .min_by_key(|e| (e.link.is_none(), (e.start - now).abs()))
}

/// The first link to a call in any of these. Anyone can send an invitation, so only the known places calls are held are
/// taken, and never another link.
pub fn call_link<'a>(texts: impl IntoIterator<Item = &'a str>) -> Option<String> {
    texts.into_iter().find_map(|text| {
        text.match_indices("https://").find_map(|(at, _)| {
            let rest = &text[at..];
            let end = rest.find(|c: char| c.is_whitespace() || c.is_control() || "<>\"'()[]{}|\\^`".contains(c));
            let link = rest[..end.unwrap_or(rest.len())].trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '_']);
            is_call(link).then(|| link.replace("&amp;", "&"))
        })
    })
}

/// What Google's links name the account to open them with by.
const ACCOUNT: &str = "authuser=";

/// A Google Meet link that opens as `address`, the account its event is in, and not as whichever the browser has first.
/// One the link already names is somebody else's. Any other link stays as it is.
pub fn for_account(link: &str, address: &str) -> String {
    let is_meet = link.split('/').nth(2).is_some_and(|host| host.eq_ignore_ascii_case("meet.google.com"));
    if !is_meet || !is_address(address) {
        return link.into();
    }
    let page = link.split('#').next().unwrap_or(link);
    let (page, asked) = page.split_once('?').unwrap_or((page, ""));
    let kept = asked.split('&').filter(|one| !one.is_empty() && !one.starts_with(ACCOUNT));
    let mut out = format!("{page}?");
    kept.for_each(|one| out.extend([one, "&"]));
    out.push_str(ACCOUNT);
    for byte in address.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte.into()),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// How many of these are held in Google Meet, and how many of those say whose account to open them with.
pub fn meets(events: &[Event]) -> (usize, usize) {
    let links = || events.iter().filter_map(|e| e.link.as_deref()).filter(|link| link.contains("//meet.google.com/"));
    (links().count(), links().filter(|link| link.contains(ACCOUNT)).count())
}

/// An email address, as far as can be told by looking.
pub fn is_address(text: &str) -> bool {
    !text.contains(|c: char| c.is_whitespace() || c.is_control() || "/:<>".contains(c))
        && text.split_once('@').is_some_and(|(name, host)| {
            !name.is_empty()
                && !host.contains('@')
                && host.split('.').count() > 1
                && host.split('.').all(|p| !p.is_empty())
        })
}

fn is_call(link: &str) -> bool {
    let Some((host, path)) = link.strip_prefix("https://").and_then(|rest| rest.split_once('/')) else { return false };
    let host = host.to_ascii_lowercase();
    let starts = |with: &[&str]| with.iter().any(|start| path.strip_prefix(start).is_some_and(|rest| !rest.is_empty()));
    match host.as_str() {
        "meet.google.com" => starts(&[""]),
        "app.slack.com" => starts(&["huddle/"]),
        "call.whatsapp.com" => starts(&["video/", "voice/"]),
        "teams.microsoft.com" => starts(&["l/meetup-join/", "meet/"]),
        "teams.live.com" => starts(&["meet/"]),
        _ if host == "zoom.us" || host.ends_with(".zoom.us") => starts(&["j/", "my/"]),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_meeting_is_counted_down_to() {
        let event = |title: &str, start, end, link: Option<&str>, people: &[&str]| Event {
            title: title.into(),
            start,
            end,
            link: link.map(String::from),
            people: people.iter().map(|name| name.to_string()).collect(),
        };
        let link = Some("https://meet.google.com/abc-defg-hij");
        let events = [
            event("Holiday", 0, DAY, link, &[]),
            event("Lunch", 95, 130, None, &[]),
            event("Review", 100, 130, link, &[]),
            event("Prices", 110, 140, None, &["Dev Patel"]),
        ];
        let says = |now| counting_down(&events, now).map(|(event, says)| (event.title.clone(), says));
        let is = |title: &str, words: &str| Some((title.to_string(), words.to_string()));
        assert_eq!(says(84), None);
        assert_eq!(says(85), is("Review", "in 15 min"));
        assert_eq!(says(99), is("Review", "in 1 min"));
        assert_eq!(says(100), is("Review", "now"));
        assert_eq!(says(101), is("Prices", "in 9 min"));
        assert_eq!(says(114), is("Prices", "now"));
        assert_eq!(says(115), None);
    }

    #[test]
    fn it_says_where_a_call_is_held() {
        let place = |link: &str| {
            let link = Some(link.to_string());
            Event { title: "Call".into(), start: 0, end: 30, link, people: Vec::new() }.place()
        };
        assert_eq!(place("https://meet.google.com/abc-defg-hij?authuser=x"), Some("Google Meet"));
        assert_eq!(place("https://us02web.zoom.us/j/123"), Some("Zoom"));
        assert_eq!(place("https://app.slack.com/huddle/T1/C1"), Some("Slack"));
        assert_eq!(place("https://notzoom.us/j/123"), None);
        assert_eq!(place("https://example.com/?to=zoom.us"), None);
    }

    fn event(title: &str, start: i64, end: i64) -> Event {
        Event { title: title.into(), start, end, link: None, people: Vec::new() }
    }

    fn titles(events: Vec<Event>, now: i64) -> Vec<String> {
        coming_up(events, now, 3).into_iter().map(|e| e.title).collect()
    }

    #[test]
    fn a_meet_link_opens_as_the_account_its_event_is_in() {
        let meet = "https://meet.google.com/abc-defg-hij";
        let mine = "https://meet.google.com/abc-defg-hij?authuser=maya%2Bwork%40example.com";
        assert_eq!(for_account(meet, "maya+work@example.com"), mine);
        assert_eq!(for_account(&format!("{meet}?authuser=0"), "maya+work@example.com"), mine, "somebody else's");
        let more = for_account(&format!("{meet}?hs=122&authuser=1&pli=1#x"), "maya@example.com");
        assert_eq!(more, format!("{meet}?hs=122&pli=1&authuser=maya%40example.com"));
        assert!(is_call(&more));
        for no in ["", "Google", "@example.com", "maya@", "maya@example", "maya @example.com", "a@b@example.com"] {
            assert_eq!(for_account(meet, no), meet, "{no}");
        }
        let zoom = "https://us02web.zoom.us/j/123?pwd=x";
        assert_eq!(for_account(zoom, "maya@example.com"), zoom);
    }

    #[test]
    fn of_the_same_event_twice_the_one_with_an_account_stays() {
        let meet = "https://meet.google.com/abc-defg-hij";
        let mine = for_account(meet, "maya@example.com");
        let at = |link: Option<&str>| Event { link: link.map(String::from), ..event("Review", 600, 660) };
        let left = coming_up(vec![at(None), at(Some(meet)), at(Some(&mine))], 590, 3);
        assert_eq!(left, [at(Some(&mine))]);
        assert_eq!(meets(&[at(None), at(Some(meet)), at(Some(&mine))]), (2, 1));
    }

    #[test]
    fn soonest_first_and_gone_once_over() {
        let events = || vec![event("later", 900, 930), event("now", 590, 620), event("over", 500, 600)];
        assert_eq!(titles(events(), 600), ["now", "later"]);
        assert_eq!(titles(events(), 619), ["now", "later"]);
        assert_eq!(titles(events(), 620), ["later"]);
        assert_eq!(titles(vec![event("a moment", 600, 600)], 600), ["a moment"]);
        assert_eq!(titles(vec![event("a moment", 600, 600)], 601), [""; 0]);
    }

    #[test]
    fn once_each_no_whole_days_and_only_so_many() {
        let linked = Event { link: Some("https://meet.google.com/abc-defg-hij".into()), ..event("sync", 10, 40) };
        let both = coming_up(vec![event("sync", 10, 40), linked.clone(), event("sync", 50, 80)], 0, 9);
        assert_eq!(both, [linked, event("sync", 50, 80)]);
        assert_eq!(titles(vec![event("holiday", 0, DAY), event("trip", -DAY, 3 * DAY)], 5), [""; 0]);
        assert_eq!(titles((0..9).map(|n| event(&n.to_string(), n, n + 5)).collect(), 0), ["0", "1", "2"]);
    }

    #[test]
    fn near_from_a_quarter_before_until_it_ends() {
        let event = event("sync", 600, 630);
        let at = |now| (event.is_near(now), event.is_on(now));
        assert_eq!(
            [584, 585, 600, 629, 630].map(at),
            [(false, false), (true, false), (true, true), (true, true), (false, false)]
        );
    }

    #[test]
    fn finds_the_link_of_the_call() {
        let link = |text: &str| call_link([text]);
        let google = "Join with Google Meet: https://meet.google.com/abc-defg-hij\nOr dial: https://tel.meet/abc?pin=1";
        assert_eq!(link(google).as_deref(), Some("https://meet.google.com/abc-defg-hij"));
        let zoom = "<a href=\"https://us02web.zoom.us/j/123?pwd=x&amp;from=addon\">Join</a>";
        assert_eq!(link(zoom).as_deref(), Some("https://us02web.zoom.us/j/123?pwd=x&from=addon"));
        assert_eq!(
            link("(https://app.slack.com/huddle/T1/C2).").as_deref(),
            Some("https://app.slack.com/huddle/T1/C2")
        );
        let second = call_link(["Room 4", "https://teams.microsoft.com/l/meetup-join/19%3a"]);
        assert_eq!(second.as_deref(), Some("https://teams.microsoft.com/l/meetup-join/19%3a"));
    }

    #[test]
    fn never_any_other_link() {
        for text in [
            "",
            "https://",
            "https://meet.google.com",
            "https://meet.google.com/",
            "http://meet.google.com/abc",
            "https://meet.google.com@evil.example/abc",
            "https://meet.google.com.evil.example/abc",
            "https://evil.example/https://meet.google",
            "https://evilzoom.us/j/1",
            "https://us02web.zoom.us/u/kd1",
            "https://teams.microsoft.com/meetingOptions/?x=1",
            "https://support.google.com/a/users/answer/9282720",
        ] {
            assert_eq!(call_link([text]), None, "{text}");
        }
    }

    #[test]
    fn a_meeting_with_a_call_is_reminded_of_once_just_before_it() {
        let call = |title: &str, start, end| Event {
            link: Some("https://meet.google.com/abc".into()),
            ..event(title, start, end)
        };
        let events = vec![call("Review", 100, 160), event("No call", 100, 130), call("All day", 0, DAY)];
        let title = |now, before, reminded: &[(String, i64)]| {
            to_remind(&events, now, before, reminded).map(|e| e.title.clone())
        };
        assert_eq!(title(98, 1, &[]), None, "not yet");
        assert_eq!(title(99, 1, &[]), Some("Review".into()));
        assert_eq!(title(95, 5, &[]), Some("Review".into()), "five minutes before, if that's chosen");
        assert_eq!(title(104, 1, &[]), Some("Review".into()), "the Mac was asleep");
        assert_eq!(title(105, 1, &[]), None, "too late");
        assert_eq!(title(99, 1, &[("Review".into(), 100)]), None, "once");
        assert_eq!(title(99, 1, &[("Review".into(), 40)]), Some("Review".into()), "last week's was another");
    }

    #[test]
    fn notes_are_named_after_the_event_theyre_taken_in() {
        let at = |title: &str, start: i64, end: i64, link: bool| Event {
            title: title.into(),
            start,
            end,
            link: link.then(|| "https://meet.google.com/abc-defg-hij".into()),
            people: Vec::new(),
        };
        let day = [
            at("Focus time", 540, 720, false),
            at("Standup", 600, 615, true),
            at("Lunch", 720, 780, false),
            at("Offsite", 0, DAY, false),
        ];
        let named = |now| taking_notes_in(&day, now, None).map(|e| e.title.as_str());
        assert_eq!(named(595), Some("Standup"), "a call about to start, over the block it's in");
        assert_eq!(named(610), Some("Standup"));
        assert_eq!(named(650), Some("Focus time"), "the call is over");
        assert_eq!(named(712), Some("Lunch"), "starting nearer than the one ending");
        assert_eq!(named(800), None, "nothing on, and a whole day isn't a meeting");
        assert_eq!(named(529), None, "too early for anything");
    }

    #[test]
    fn a_call_in_another_app_isnt_the_event_going_on() {
        let held = |link: Option<&str>| [Event { link: link.map(String::from), ..event("Review", 600, 660) }];
        let named = |link, call| taking_notes_in(&held(link), 630, call).is_some();
        let meet = Some("https://meet.google.com/abc-defg-hij");
        assert!(!named(meet, Some(CallApp::WhatsApp)));
        assert!(!named(meet, Some(CallApp::Slack)));
        assert!(named(meet, Some(CallApp::Chrome)));
        assert!(named(meet, None), "started by hand, with no call seen yet");
        assert!(named(Some("https://call.whatsapp.com/video/abc"), Some(CallApp::WhatsApp)));
        assert!(named(Some("https://app.slack.com/huddle/T1/C1"), Some(CallApp::Slack)));
        assert!(named(None, Some(CallApp::WhatsApp)), "it doesn't say where it's held");
    }
}
