// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! They press the key they want to talk with, in setup or Settings. What they press meanwhile goes to no app; and since
//! that would be a dead keyboard if it went on, it's only while that window is in front and keeps asking.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};
use voice_core::talk_key::{Pressed, Recorder, TalkKey};

/// With nothing pressed for this long, it's given up.
const WAITS: Duration = Duration::from_secs(12);
/// The window asks many times a second. Once it hasn't for this long, keys are the apps' again.
const ASKED: Duration = Duration::from_millis(600);

struct Listening {
    recorder: Recorder,
    /// When it began, or was last answered.
    since: Instant,
    asked: Instant,
    answer: Option<Answer>,
}

enum Answer {
    Key(TalkKey),
    No(String),
    Stopped,
}

static LISTENING: Mutex<Option<Listening>> = Mutex::new(None);

/// What came of asking again.
#[derive(Debug, PartialEq)]
pub enum Look {
    Same,
    /// What's shown is another thing now.
    Changed,
    Chosen(TalkKey),
}

/// A window that's asking for a key.
#[derive(Debug)]
pub struct Asking {
    /// Why the last one pressed can't be it.
    pub why: Option<String>,
}

impl Asking {
    pub fn begin() -> Self {
        let now = Instant::now();
        if let Ok(mut listening) = LISTENING.lock() {
            *listening = Some(Listening { recorder: Recorder::default(), since: now, asked: now, answer: None });
        }
        Self { why: None }
    }

    /// Called often while the window shows it; `in_front`, or it's over.
    pub fn look(asking: &mut Option<Self>, in_front: bool) -> Look {
        let Some(shown) = asking else { return Look::Same };
        let Ok(mut held) = LISTENING.lock() else { return Look::Same };
        let answer = match &mut *held {
            Some(now) if in_front && now.since.elapsed() < WAITS => {
                now.asked = Instant::now();
                now.answer.take()
            }
            _ => Some(Answer::Stopped),
        };
        match answer {
            None => Look::Same,
            Some(Answer::No(why)) => {
                shown.why = Some(why);
                Look::Changed
            }
            Some(Answer::Key(key)) => {
                (*held, *asking) = (None, None);
                Look::Chosen(key)
            }
            Some(Answer::Stopped) => {
                (*held, *asking) = (None, None);
                Look::Changed
            }
        }
    }

    pub fn stop(asking: &mut Option<Self>) {
        if asking.take().is_some()
            && let Ok(mut listening) = LISTENING.lock()
        {
            *listening = None;
        }
    }
}

/// Whether keys pressed now are for this, and for nothing else.
pub fn is_on() -> bool {
    LISTENING.lock().is_ok_and(|now| now.as_ref().is_some_and(|now| now.asked.elapsed() < ASKED))
}

/// A key pressed while it's on.
pub fn press(pressed: Pressed) {
    if let Ok(mut held) = LISTENING.lock()
        && let Some(now) = &mut *held
        && let Some(made) = now.recorder.press(pressed)
        && !matches!(now.answer, Some(Answer::Key(_)))
    {
        now.since = Instant::now();
        now.answer = Some(made.map_or_else(Answer::No, Answer::Key));
    }
}

/// Escape: the key stays as it was.
pub fn give_up() {
    if let Ok(mut held) = LISTENING.lock()
        && let Some(now) = &mut *held
    {
        now.answer = Some(Answer::Stopped);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voice_core::talk_key::{ALT, CTRL};

    #[test]
    fn it_listens_while_its_window_asks_and_no_longer() {
        let _one = super::super::KEYS.lock();
        assert!(!is_on());
        let mut asking = Some(Asking::begin());
        assert!(is_on());
        press(Pressed::Key(0xFFFF));
        assert_eq!(Asking::look(&mut asking, true), Look::Changed);
        assert!(asking.as_ref().is_some_and(|asking| asking.why.is_some()), "it says why, and goes on");
        for down in [true, false] {
            press(Pressed::Held { which: ALT, right: true, down });
        }
        assert_eq!(Asking::look(&mut asking, true), Look::Chosen(TalkKey::RightOption));
        assert!(asking.is_none() && !is_on());

        asking = Some(Asking::begin());
        give_up();
        assert_eq!((Asking::look(&mut asking, true), asking.is_none()), (Look::Changed, true));
        asking = Some(Asking::begin());
        assert_eq!((Asking::look(&mut asking, false), is_on()), (Look::Changed, false), "another window's in front");

        let _left = Asking::begin();
        press(Pressed::Held { which: CTRL, right: false, down: true });
        std::thread::sleep(ASKED + Duration::from_millis(50));
        assert!(!is_on(), "nobody asks any more: the keyboard is the apps' again");
    }
}
