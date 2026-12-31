// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The person's calendar, for what's coming up on Home: read, never changed. It's the Mac's own, so a Google or Outlook
//! calendar is there once its account is added in System Settings. Nothing read is kept, logged or sent anywhere, but for
//! the link of a call they join: a Google Meet one tells Google which of their accounts to open it with.

use std::sync::{Mutex, PoisonError};
pub use voice_core::calendar::{Event, coming_up, taking_notes_in};
use voice_core::onboarding::Permission;

pub const SETTINGS: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars";
pub const ACCOUNTS: &str = "x-apple.systempreferences:com.apple.Internet-Accounts-Settings.extension";
/// How far ahead it looks.
const DAYS: u32 = 7;

/// Whether the Mac lets the app read it. Looking never asks.
pub fn permission() -> Permission {
    system::permission()
}

/// Has macOS ask the person, once. Only for when they clicked to connect it.
pub fn ask() {
    system::ask();
}

/// The coming week's events, in no order, without whole days and those called off or turned down. It can take a moment:
/// not for the app's own thread.
pub fn read() -> Vec<Event> {
    static SAID: Mutex<Option<(usize, usize)>> = Mutex::new(None);
    let events = system::read();
    // only how many, and only when that's news
    let found = voice_core::calendar::meets(&events);
    if SAID.lock().unwrap_or_else(PoisonError::into_inner).replace(found) != Some(found) {
        eprintln!("calendar: {} Google Meet calls this week, the account known for {}", found.0, found.1);
    }
    events
}

/// Minutes since 1970 on this computer's clock.
pub fn now() -> i64 {
    system::now()
}

/// Opens a call's link in the browser, or in the app it belongs to.
pub fn join(link: &str) -> std::io::Result<()> {
    // TODO(windows): `open` is the Mac's
    std::process::Command::new(crate::onboarding::OPENER).arg(link).status().map(|_| ())
}

#[cfg(target_os = "macos")]
mod system {
    use super::{DAYS, Event};
    use block2::RcBlock;
    use objc2::{
        class, msg_send,
        rc::{Retained, autoreleasepool},
        runtime::{Bool, NSObject},
    };
    use objc2_foundation::{NSArray, NSError, NSString, NSURL};
    use voice_core::{
        calendar::{call_link, for_account, is_address},
        onboarding::Permission,
    };

    #[link(name = "EventKit", kind = "framework")]
    unsafe extern "C" {}

    /// EKEntityTypeEvent
    const EVENTS: usize = 0;
    /// EKEventStatusCanceled
    const CALLED_OFF: isize = 3;
    /// EKParticipantStatusDeclined
    const TURNED_DOWN: isize = 3;

    fn store() -> Retained<NSObject> {
        // SAFETY: an ordinary object; making one doesn't ask for anything
        unsafe { msg_send![class!(EKEventStore), new] }
    }

    pub fn permission() -> Permission {
        // SAFETY: a class method that only looks: 0 not asked, 1 not allowed here, 2 turned down, 3 allowed, 4 only adding
        let status: isize = unsafe { msg_send![class!(EKEventStore), authorizationStatusForEntityType: EVENTS] };
        match status {
            0 => Permission::NotAsked,
            3 => Permission::Allowed,
            _ => Permission::Blocked,
        }
    }

    pub fn ask() {
        let store = store();
        // the store has to last until there's an answer; the answer itself is looked for with `permission`
        let held = store.clone();
        let answered = RcBlock::new(move |_: Bool, _: *mut NSError| {
            let _ = &held;
        });
        // SAFETY: there from macOS 14; it copies the block, which takes what it's called with
        unsafe { msg_send![&*store, requestFullAccessToEventsWithCompletion: &*answered] }
    }

    pub fn read() -> Vec<Event> {
        autoreleasepool(|_| {
            let store = store();
            // SAFETY: two dates, then a search made with them for all calendars, by the store that made it
            let found: Option<Retained<NSArray<NSObject>>> = unsafe {
                let from: Retained<NSObject> = msg_send![class!(NSDate), date];
                let week = f64::from(DAYS) * 86_400.;
                let to: Retained<NSObject> = msg_send![class!(NSDate), dateWithTimeIntervalSinceNow: week];
                let every: Option<&NSArray<NSObject>> = None;
                let search: Retained<NSObject> =
                    msg_send![&*store, predicateForEventsWithStartDate: &*from, endDate: &*to, calendars: every];
                msg_send![&*store, eventsMatchingPredicate: &*search]
            };
            found.map(|found| found.iter().filter_map(|event| plain(&event)).collect()).unwrap_or_default()
        })
    }

    /// What's shown of an EKEvent; None for one that isn't a meeting to go to.
    pub(super) fn plain(event: &NSObject) -> Option<Event> {
        // SAFETY: properties of every EKEvent, each of which may be nil where it's an Option here
        unsafe {
            let all_day: bool = msg_send![event, isAllDay];
            let status: isize = msg_send![event, status];
            if all_day || status == CALLED_OFF || turned_down(event) {
                return None;
            }
            let start: Option<Retained<NSObject>> = msg_send![event, startDate];
            let end: Option<Retained<NSObject>> = msg_send![event, endDate];
            let title: Option<Retained<NSString>> = msg_send![event, title];
            let url: Option<Retained<NSURL>> = msg_send![event, URL];
            let place: Option<Retained<NSString>> = msg_send![event, location];
            let notes: Option<Retained<NSString>> = msg_send![event, notes];
            let url = url.and_then(|url| url.absoluteString());
            let texts = [url, place, notes].map(|text| text.map(|text| text.to_string()).unwrap_or_default());
            let title = title.map(|title| title.to_string()).unwrap_or_default();
            // one line, however it was written
            let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
            let link = call_link(texts.iter().map(String::as_str));
            Some(Event {
                title: if title.is_empty() { "No title".into() } else { title },
                start: local_minutes(&*start?),
                end: local_minutes(&*end?),
                link: link.map(|link| account(event).map_or(link.clone(), |address| for_account(&link, &address))),
                people: invited(event),
            })
        }
    }

    /// The address of theirs an event is for: the one invited, or that made it, or its calendar's account.
    fn account(event: &NSObject) -> Option<String> {
        // SAFETY: properties of an EKEvent, its EKCalendar and that one's EKSource; each may be nil
        let (people, by, calendar) = unsafe {
            let people: Option<Retained<NSArray<NSObject>>> = msg_send![event, attendees];
            let by: Option<Retained<NSObject>> = msg_send![event, organizer];
            let calendar: Option<Retained<NSObject>> = msg_send![event, calendar];
            (people, by, calendar)
        };
        let invited = people.iter().flat_map(|people| people.iter()).chain(by).find_map(|one| {
            // SAFETY: properties of every EKParticipant
            let (me, url): (bool, Option<Retained<NSURL>>) =
                unsafe { (msg_send![&*one, isCurrentUser], msg_send![&*one, URL]) };
            let url = url.filter(|_| me)?.absoluteString()?.to_string();
            let start = url.get(..7).filter(|start| start.eq_ignore_ascii_case("mailto:"))?;
            Some(url[start.len()..].replace("%2B", "+").replace("%40", "@")).filter(|address| is_address(address))
        });
        invited.or_else(|| {
            let calendar = calendar?;
            // SAFETY: as above
            let (account, title, theirs): (Option<Retained<NSString>>, Option<Retained<NSString>>, bool) = unsafe {
                let source: Option<Retained<NSObject>> = msg_send![&*calendar, source];
                let account = source.and_then(|source| msg_send![&*source, title]);
                (account, msg_send![&*calendar, title], msg_send![&*calendar, allowsContentModifications])
            };
            // Google names a person's main calendar by their address; one they can't change is somebody else's
            let title = title.filter(|_| theirs);
            [account, title].into_iter().flatten().map(|name| name.to_string()).find(|name| is_address(name))
        })
    }

    /// The names of the others invited; none for those the calendar has only an address for.
    fn invited(event: &NSObject) -> Vec<String> {
        // SAFETY: an array of EKParticipant, or nil when nobody was invited
        let people: Option<Retained<NSArray<NSObject>>> = unsafe { msg_send![event, attendees] };
        let mut names: Vec<String> = Vec::new();
        for one in people.iter().flat_map(|people| people.iter()) {
            // SAFETY: properties of every EKParticipant; the name may be nil
            let (me, name): (bool, Option<Retained<NSString>>) =
                unsafe { (msg_send![&*one, isCurrentUser], msg_send![&*one, name]) };
            let Some(name) = name.and_then(|name| voice_core::names::clean(&name.to_string())) else { continue };
            // an address where a name would be says nothing about how it's spelled
            if !me && !name.contains('@') && !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// The person said no to the invitation.
    fn turned_down(event: &NSObject) -> bool {
        // SAFETY: an array of EKParticipant, or nil when nobody was invited
        let people: Option<Retained<NSArray<NSObject>>> = unsafe { msg_send![event, attendees] };
        people.is_some_and(|people| {
            people.iter().any(|one| {
                // SAFETY: properties of every EKParticipant
                let (me, answer): (bool, isize) =
                    unsafe { (msg_send![&*one, isCurrentUser], msg_send![&*one, participantStatus]) };
                me && answer == TURNED_DOWN
            })
        })
    }

    /// With the clock of the date itself: summer time may begin in between.
    fn local_minutes(date: &NSObject) -> i64 {
        // SAFETY: an NSDate, and the Mac's own time zone
        let (since_1970, ahead): (f64, isize) = unsafe {
            let zone: Retained<NSObject> = msg_send![class!(NSTimeZone), localTimeZone];
            (msg_send![date, timeIntervalSince1970], msg_send![&*zone, secondsFromGMTForDate: date])
        };
        (since_1970.floor() as i64 + ahead as i64).div_euclid(60)
    }

    pub fn now() -> i64 {
        // SAFETY: the date now
        let date: Retained<NSObject> = unsafe { msg_send![class!(NSDate), date] };
        local_minutes(&date)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// An event of the Mac's own kind, never saved: that takes no permission.
        #[test]
        fn reads_an_event_as_macos_has_it() {
            let store = store();
            let text = NSString::from_str;
            // SAFETY: properties of an EKEvent, set to what they hold
            let event = unsafe {
                let event: Retained<NSObject> = msg_send![class!(EKEvent), eventWithEventStore: &*store];
                let start: Retained<NSObject> =
                    msg_send![class!(NSDate), dateWithTimeIntervalSince1970: 1_800_000_059f64];
                let end: Retained<NSObject> =
                    msg_send![class!(NSDate), dateWithTimeIntervalSince1970: 1_800_001_860f64];
                let () = msg_send![&*event, setStartDate: &*start];
                let () = msg_send![&*event, setEndDate: &*end];
                let () = msg_send![&*event, setTitle: &*text("  Booking\npage ")];
                let () = msg_send![&*event, setNotes: &*text("Join: https://meet.google.com/abc-defg-hij\nThanks")];
                event
            };
            let read = plain(&event).expect("a meeting");
            assert_eq!(read.title, "Booking page");
            assert_eq!(read.end - read.start, 31);
            assert_eq!(
                read.start.rem_euclid(15),
                1_800_000_059i64.div_euclid(60).rem_euclid(15),
                "zones go by quarters"
            );
            assert_eq!(read.link.as_deref(), Some("https://meet.google.com/abc-defg-hij"));
            // SAFETY: a calendar never saved either, as Google names a person's main one
            unsafe {
                let calendar: Retained<NSObject> =
                    msg_send![class!(EKCalendar), calendarForEntityType: EVENTS, eventStore: &*store];
                let () = msg_send![&*calendar, setTitle: &*text("maya@example.com")];
                let () = msg_send![&*event, setCalendar: &*calendar];
            }
            let link = plain(&event).and_then(|read| read.link);
            assert_eq!(link.as_deref(), Some("https://meet.google.com/abc-defg-hij?authuser=maya%40example.com"));
            // SAFETY: as above
            unsafe {
                let () = msg_send![&*event, setAllDay: true];
            }
            assert_eq!(plain(&event), None);
        }

        /// The search itself, where it's not allowed: macOS finds nothing, and doesn't ask. Never run on a calendar that
        /// may be read.
        #[test]
        #[ignore = "talks to this Mac's calendar service"]
        fn searching_without_permission_finds_nothing() {
            if permission() != Permission::Allowed {
                assert!(read().is_empty());
            }
            // only that it's there: calling it would ask the person
            let asks = objc2::sel!(requestFullAccessToEventsWithCompletion:);
            assert!(class!(EKEventStore).instance_method(asks).is_some());
        }

        #[test]
        fn now_is_what_the_clock_says() {
            let said = crate::meetings_window::notes::When::now().expect("a date").minutes();
            assert!((now() - said).abs() <= 1, "{} and {said}", now());
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::{DAYS, Event};
    use voice_core::onboarding::Permission;

    // TODO(windows): appointments of the Windows calendar
    pub fn permission() -> Permission {
        Permission::Blocked
    }

    pub fn ask() {}

    pub fn read() -> Vec<Event> {
        let _ = DAYS;
        Vec::new()
    }

    pub fn now() -> i64 {
        crate::meetings_window::notes::When::now().map_or(0, |now| now.minutes())
    }
}
