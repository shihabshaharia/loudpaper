// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Whether a call is on, from which apps are using the microphone and playing sound: when to offer to take notes, and
//! when the call is over.

use crate::Millis;

/// An app calls are made in. A browser is only known to be in some call: which site, macOS doesn't say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallApp {
    Slack,
    WhatsApp,
    Chrome,
    Arc,
    Safari,
}

impl CallApp {
    /// From the bundle identifier of the app or one of its helpers (`com.google.Chrome.helper`), which may write it in
    /// other capitals: Arc's is `company.thebrowser.browser.helper`.
    pub fn of(bundle: &str) -> Option<Self> {
        let bundle = bundle.to_ascii_lowercase();
        [
            ("com.tinyspeck.slackmacgap", Self::Slack),
            ("net.whatsapp.whatsapp", Self::WhatsApp),
            ("com.google.chrome", Self::Chrome),
            ("company.thebrowser.browser", Self::Arc),
            ("com.apple.safari", Self::Safari),
        ]
        .into_iter()
        .find(|(id, _)| bundle.strip_prefix(id).is_some_and(|rest| rest.is_empty() || rest.starts_with('.')))
        .map(|(_, app)| app)
    }

    pub fn is_browser(self) -> bool {
        matches!(self, Self::Chrome | Self::Arc | Self::Safari)
    }

    /// What the offer calls it.
    pub fn call(self) -> &'static str {
        match self {
            Self::Slack => "Slack call",
            Self::WhatsApp => "WhatsApp call",
            Self::Chrome => "Call in Chrome",
            Self::Arc => "Call in Arc",
            Self::Safari => "Call in Safari",
        }
    }
}

/// Where a call was, as its notes keep it. A browser's is known to be in Google Meet once Meet's page has been seen, or
/// the calendar's link goes there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallPlace {
    WhatsApp,
    Meet,
    Slack,
    Browser,
}

impl CallPlace {
    pub const ALL: [Self; 4] = [Self::WhatsApp, Self::Meet, Self::Slack, Self::Browser];

    pub fn of(app: CallApp, meet: bool) -> Self {
        match app {
            CallApp::Slack => Self::Slack,
            CallApp::WhatsApp => Self::WhatsApp,
            _ if meet => Self::Meet,
            _ => Self::Browser,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::WhatsApp => "WhatsApp",
            Self::Meet => "Google Meet",
            Self::Slack => "Slack",
            Self::Browser => "Browser",
        }
    }

    /// What a call there is called while nobody knows whom it was with.
    pub fn call(self) -> &'static str {
        match self {
            Self::WhatsApp => "WhatsApp call",
            Self::Meet => "Google Meet call",
            Self::Slack => "Slack call",
            Self::Browser => "Call in the browser",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|place| place.name() == name)
    }
}

/// What an app is doing with sound right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Using {
    pub app: CallApp,
    pub microphone: bool,
    pub sound: bool,
}

/// What the app's notes are doing, so it's offered only when it can be taken up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notes {
    /// None being taken: offer.
    Off,
    /// Being taken already: nothing to offer, for this call at all.
    On,
    /// The last ones are still being finished, or another call's offer is up: offer once that's done.
    Busy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A call has begun: offer to take notes. Once for each call.
    Offer(CallApp),
    /// It seems to be over: time to ask.
    Ending(CallApp),
    /// It wasn't: it goes on.
    Back(CallApp),
    /// The call is over.
    Over(CallApp),
}

/// Microphone and sound together for this long, 2 s, is a call. A voice note uses only the microphone; a sound playing
/// while one is recorded is over sooner.
const CALL_AFTER_MS: Millis = 2_000;
/// Neither for this long, 5 s: it seems to be over.
const ENDING_AFTER_MS: Millis = 5_000;
/// Then this much longer, 15 s, until it is: time to say it isn't, and for a call that dropped to come back.
pub const ASKED_MS: Millis = 15_000;
/// No microphone in a browser for this long, 5 min, though there's sound: over too, as the sound may be a video watched
/// after the call. In the other apps it's someone who has muted themselves.
const NO_MICROPHONE_MS: Millis = 5 * 60_000;

/// A call that has used the microphone this long, a minute, is surely one.
const SURELY_MS: Millis = 60_000;

#[derive(Debug)]
struct Call {
    app: CallApp,
    /// Both in use since then.
    since: Millis,
    /// It has lasted long enough to be one.
    on: bool,
    offered: bool,
    ending: bool,
    microphone_at: Millis,
    heard_at: Millis,
    /// How long it has used the microphone in all.
    talked: Millis,
    looked_at: Millis,
}

#[derive(Debug, Default)]
pub struct Calls {
    calls: Vec<Call>,
}

impl Calls {
    /// The app a call is going on in; the first, if there are more.
    pub fn going_on(&self) -> Option<CallApp> {
        self.calls.iter().find(|call| call.on).map(|call| call.app)
    }

    /// The same, once it has used the microphone for a minute: a real call, not a page trying the microphone while
    /// people talk in the room.
    pub fn surely_going_on(&self) -> Option<CallApp> {
        self.calls.iter().find(|call| call.on && call.talked >= SURELY_MS).map(|call| call.app)
    }

    /// The apps using the microphone or playing sound, looked at every second or so.
    pub fn look(&mut self, now: Millis, using: &[Using], notes: Notes) -> Vec<Event> {
        let doing = |app: CallApp| {
            let its = || using.iter().filter(|u| u.app == app);
            // an app's helpers may share it out: one has the microphone, another plays
            (its().any(|u| u.microphone), its().any(|u| u.sound))
        };
        for Using { app, .. } in using {
            if doing(*app) == (true, true) && !self.calls.iter().any(|call| call.app == *app) {
                let (app, since) = (*app, now);
                let (on, offered, ending) = (false, false, false);
                let (microphone_at, heard_at, looked_at) = (now, now, now);
                let talked = 0;
                self.calls.push(Call { app, since, on, offered, ending, microphone_at, heard_at, talked, looked_at });
            }
        }
        let mut notes = notes;
        let mut events = Vec::new();
        self.calls.retain_mut(|call| {
            let (microphone, sound) = doing(call.app);
            if !call.on {
                if !(microphone && sound) {
                    return false;
                }
                call.on = now.saturating_sub(call.since) >= CALL_AFTER_MS;
            }
            let passed = now.saturating_sub(std::mem::replace(&mut call.looked_at, now));
            if microphone {
                call.microphone_at = now;
                call.talked += passed;
            }
            if microphone || sound {
                call.heard_at = now;
            }
            let ends = match call.heard_at + ENDING_AFTER_MS {
                quiet if call.app.is_browser() => quiet.min(call.microphone_at + NO_MICROPHONE_MS),
                quiet => quiet,
            };
            if now >= ends + ASKED_MS {
                events.push(Event::Over(call.app));
                return false;
            }
            let ending = now >= ends;
            if std::mem::replace(&mut call.ending, ending) != ending {
                events.push(if ending { Event::Ending(call.app) } else { Event::Back(call.app) });
            }
            if call.on && !call.offered {
                match notes {
                    Notes::On => call.offered = true,
                    Notes::Off if microphone => {
                        call.offered = true;
                        notes = Notes::Busy;
                        events.push(Event::Offer(call.app));
                    }
                    Notes::Off | Notes::Busy => {}
                }
            }
            true
        });
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CallApp::*;

    /// Looks once a second for `seconds` from `from`, and what came of it with the second it did.
    fn watch(
        calls: &mut Calls,
        from: u64,
        seconds: u64,
        using: &[(CallApp, bool, bool)],
        notes: Notes,
    ) -> Vec<(u64, Event)> {
        let using: Vec<Using> =
            using.iter().map(|&(app, microphone, sound)| Using { app, microphone, sound }).collect();
        (from..from + seconds)
            .flat_map(|s| calls.look(s * 1_000, &using, notes).into_iter().map(move |event| (s, event)))
            .collect()
    }

    #[test]
    fn apps_are_known_by_their_helpers_too() {
        assert_eq!(CallApp::of("com.tinyspeck.slackmacgap.helper"), Some(Slack));
        assert_eq!(CallApp::of("com.google.Chrome"), Some(Chrome));
        assert_eq!(CallApp::of("company.thebrowser.Browser"), Some(Arc));
        assert_eq!(CallApp::of("company.thebrowser.browser.helper"), Some(Arc));
        assert_eq!(CallApp::of("com.google.ChromeRemoteDesktop"), None);
        assert_eq!(CallApp::of("local.voice-app"), None, "Loudpaper's own microphone isn't a call");
        assert_eq!(CallApp::of("com.granola.app.helper"), None);
    }

    #[test]
    fn a_call_is_surely_one_after_a_minute_of_microphone() {
        let mut calls = Calls::default();
        watch(&mut calls, 0, 3, &[(Chrome, true, true)], Notes::On);
        // a page tried the microphone, then a video plays while people talk in the room
        watch(&mut calls, 3, 200, &[(Chrome, false, true)], Notes::On);
        assert_eq!((calls.going_on(), calls.surely_going_on()), (Some(Chrome), None));
        let mut calls = Calls::default();
        watch(&mut calls, 0, 60, &[(Chrome, true, true)], Notes::On);
        assert_eq!(calls.surely_going_on(), None);
        watch(&mut calls, 60, 2, &[(Chrome, true, true)], Notes::On);
        assert_eq!(calls.surely_going_on(), Some(Chrome));
    }

    #[test]
    fn a_call_is_offered_once_and_over_when_both_stop() {
        let mut calls = Calls::default();
        assert_eq!(watch(&mut calls, 0, 60, &[(Slack, true, true)], Notes::Off), [(2, Event::Offer(Slack))]);
        let after = watch(&mut calls, 60, 30, &[], Notes::Off);
        assert_eq!(after, [(64, Event::Ending(Slack)), (79, Event::Over(Slack))]);
        // the next call is offered again
        assert_eq!(watch(&mut calls, 100, 10, &[(Slack, true, true)], Notes::Off), [(102, Event::Offer(Slack))]);
    }

    #[test]
    fn the_microphone_in_one_helper_and_the_sound_in_another_are_one_call() {
        let mut calls = Calls::default();
        let using = [(Chrome, true, false), (Chrome, false, true)];
        assert_eq!(watch(&mut calls, 0, 9, &using, Notes::Off), [(2, Event::Offer(Chrome))]);
    }

    #[test]
    fn a_voice_note_a_video_or_a_blip_is_no_call() {
        let mut calls = Calls::default();
        assert_eq!(watch(&mut calls, 0, 60, &[(WhatsApp, true, false)], Notes::Off), []);
        assert_eq!(watch(&mut calls, 60, 60, &[(Chrome, false, true)], Notes::Off), []);
        // a voice note in one app while another plays
        assert_eq!(watch(&mut calls, 120, 60, &[(WhatsApp, true, false), (Chrome, false, true)], Notes::Off), []);
        // a message's sound while recording one
        assert_eq!(watch(&mut calls, 180, 2, &[(Slack, true, true)], Notes::Off), []);
        assert_eq!(watch(&mut calls, 182, 30, &[(Slack, true, false)], Notes::Off), []);
    }

    #[test]
    fn muted_or_dropped_for_a_moment_it_goes_on() {
        let mut calls = Calls::default();
        watch(&mut calls, 0, 10, &[(Slack, true, true)], Notes::Off);
        assert_eq!(watch(&mut calls, 10, 240, &[(Slack, false, true)], Notes::On), [], "muted for four minutes");
        let mut long = Calls::default();
        watch(&mut long, 0, 10, &[(Slack, true, true)], Notes::Off);
        assert_eq!(watch(&mut long, 10, 3_600, &[(Slack, false, true)], Notes::On), [], "muted for an hour");
        assert_eq!(watch(&mut calls, 250, 10, &[(Slack, true, true)], Notes::On), []);
        assert_eq!(watch(&mut calls, 260, 4, &[], Notes::On), [], "nothing for a moment");
        assert_eq!(watch(&mut calls, 264, 10, &[], Notes::On), [(264, Event::Ending(Slack))], "dropped");
        assert_eq!(
            watch(&mut calls, 274, 10, &[(Slack, true, true)], Notes::Off),
            [(274, Event::Back(Slack))],
            "the same call, offered already"
        );
        let after = watch(&mut calls, 284, 30, &[], Notes::On);
        assert_eq!(after, [(288, Event::Ending(Slack)), (303, Event::Over(Slack))], "asked again the next time");
    }

    #[test]
    fn a_video_after_a_call_in_a_browser_isnt_the_call() {
        let mut calls = Calls::default();
        watch(&mut calls, 0, 10, &[(Chrome, true, true)], Notes::Off);
        let after = watch(&mut calls, 10, 600, &[(Chrome, false, true)], Notes::On);
        assert_eq!(after, [(309, Event::Ending(Chrome)), (324, Event::Over(Chrome))]);
    }

    #[test]
    fn with_notes_on_nothing_is_offered_and_while_busy_it_waits() {
        let mut calls = Calls::default();
        assert_eq!(watch(&mut calls, 0, 20, &[(Slack, true, true)], Notes::On), []);
        assert_eq!(
            watch(&mut calls, 20, 20, &[(Slack, true, true)], Notes::Off),
            [],
            "they stopped the notes themselves"
        );
        assert_eq!(watch(&mut calls, 40, 20, &[(Slack, true, true), (Arc, true, true)], Notes::Busy), []);
        let both = [(Slack, true, true), (Arc, true, true)];
        assert_eq!(watch(&mut calls, 60, 5, &both, Notes::Off), [(60, Event::Offer(Arc))]);
    }
}
