// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The first-run walk-through: which steps to show, and when each may be left.

/// Whether the app may use something macOS guards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    NotAsked,
    Allowed,
    Blocked,
}

/// What the Mac allows right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checks {
    pub microphone: Permission,
    /// Accessibility, which pasting and pressing keys need.
    pub pasting: bool,
    /// Whether the 🌐 (Fn) key does nothing of the Mac's own, so holding it can't also open emoji or dictation.
    pub fn_key_free: bool,
    /// Which key is held to talk was theirs to choose once.
    pub key_chosen: bool,
    /// They've chosen whether, and for how long, their meetings' sound is kept.
    pub audio_chosen: bool,
    /// They've been asked whether to connect AI apps, whatever they said.
    pub ai_asked: bool,
    /// The models of the languages they speak are on this Mac. Until they are, nothing can be heard.
    pub models: bool,
    /// They've chosen whether meetings get summaries, which needs a model fetched for it.
    pub summaries_asked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Which languages they speak: each has its own models to fetch.
    Languages,
    /// Giving their own Gemini key for summaries, or choosing the model on this Mac, or none.
    Summaries,
    /// Only for someone set up before, when this copy lacks its models: that they're coming. May be left meanwhile.
    Models,
    Microphone,
    Pasting,
    /// Which key is held to talk: Fn may be another app's already.
    TalkKey,
    /// How long a meeting's sound is kept, if at all: they choose, nothing is chosen for them.
    MeetingAudio,
    /// Connecting AI apps, such as Claude, to read the meetings. Can be left for later.
    AiApps,
    TryIt,
}

/// What they said "Not now" to when they finished setup, so it isn't asked for at every launch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Without {
    pub microphone: bool,
    pub pasting: bool,
}

/// Opens by itself for someone who hasn't finished it, and can't dictate yet or has choices still to make (closed part
/// way, or Loudpaper restarted for a permission). And for someone who has, when this copy isn't allowed what it was: macOS
/// forgets that with a new version or another copy, while their settings stay. A working setup is never interrupted.
pub fn shows_at_launch(finished: bool, checks: Checks, without: Without) -> bool {
    if finished {
        // turned off by hand is their choice; never asked, it's this copy that's new
        let microphone = checks.microphone == Permission::NotAsked && !without.microphone;
        return microphone || (!checks.pasting && !without.pasting);
    }
    checks.microphone != Permission::Allowed
        || !checks.pasting
        || !checks.audio_chosen
        || !checks.ai_asked
        || !checks.models
        || !checks.summaries_asked
}

/// The steps, worked out once when it opens so none vanish part way. Ones already done are left out, unless asked for
/// from the menu.
pub fn steps(checks: Checks, everything: bool) -> Vec<Step> {
    // a new person sees how far they are at the foot of every step
    let only_models = !checks.models && checks.summaries_asked;
    let needed = |step: &Step| match step {
        // asked just before summaries: once those are chosen, so were the languages
        Step::Languages => !checks.summaries_asked,
        Step::Summaries => !checks.summaries_asked,
        Step::Models => only_models,
        Step::Microphone => checks.microphone != Permission::Allowed,
        Step::Pasting => !checks.pasting,
        Step::TalkKey => !checks.key_chosen,
        Step::MeetingAudio => !checks.audio_chosen,
        Step::AiApps => !checks.ai_asked,
        Step::TryIt => true,
    };
    let all = [
        Step::Languages,
        Step::Summaries,
        Step::Models,
        Step::Microphone,
        Step::Pasting,
        Step::TalkKey,
        Step::MeetingAudio,
        Step::AiApps,
        Step::TryIt,
    ];
    // only dictation is on Windows yet
    let about_meetings = |step: &Step| matches!(step, Step::Summaries | Step::MeetingAudio | Step::AiApps);
    let all = all.into_iter().filter(|step| !(cfg!(windows) && about_meetings(step)));
    all.filter(|step| needed(step) || (everything && *step != Step::Models)).collect()
}

/// Whether "Continue" works yet. Whichever key is held to talk is fine; the permissions can be skipped with "Not now", but how
/// long meetings' sound is kept must be chosen, and so must whether there are summaries (the languages' models go on
/// being fetched meanwhile). That a language is ticked is for the window to see: it keeps them until they go on.
pub fn done(step: Step, checks: Checks) -> bool {
    match step {
        Step::Summaries => checks.summaries_asked,
        Step::Microphone => checks.microphone == Permission::Allowed,
        Step::Pasting => checks.pasting,
        Step::MeetingAudio => checks.audio_chosen,
        Step::Languages | Step::Models | Step::TalkKey | Step::AiApps | Step::TryIt => true,
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    const NEW_MAC: Checks = Checks {
        microphone: Permission::NotAsked,
        pasting: false,
        fn_key_free: false,
        key_chosen: false,
        audio_chosen: false,
        ai_asked: false,
        models: false,
        summaries_asked: false,
    };
    const SET_UP: Checks = Checks {
        microphone: Permission::Allowed,
        pasting: true,
        fn_key_free: true,
        key_chosen: true,
        audio_chosen: true,
        ai_asked: true,
        models: true,
        summaries_asked: true,
    };

    #[test]
    fn a_new_mac_gets_every_step() {
        assert!(shows_at_launch(false, NEW_MAC, Without::default()));
        assert_eq!(steps(NEW_MAC, false).len(), 8);
        assert_eq!(
            steps(NEW_MAC, false)[..2],
            [Step::Languages, Step::Summaries],
            "nothing is heard without the first"
        );
    }

    #[test]
    fn a_working_setup_is_left_alone() {
        assert!(!shows_at_launch(false, SET_UP, Without::default()));
        let unchosen = Checks { audio_chosen: false, ..SET_UP };
        assert!(
            shows_at_launch(false, unchosen, Without::default()),
            "restarted for a permission before the sound was chosen"
        );
        assert!(!shows_at_launch(true, unchosen, Without::default()));
        assert_eq!(steps(SET_UP, false), [Step::TryIt]);
        assert_eq!(steps(SET_UP, true).len(), 8, "from the menu, everything");
        let fetching = Checks { models: false, ..SET_UP };
        assert!(shows_at_launch(false, fetching, Without::default()), "quit while the models were still coming");
        assert_eq!(steps(fetching, false), [Step::Models, Step::TryIt]);
        assert!(done(Step::Models, fetching), "left while they come");
        assert!(!done(Step::Summaries, Checks { summaries_asked: false, ..SET_UP }), "summaries are theirs to choose");
    }

    #[test]
    fn a_new_copy_beside_old_settings_asks_for_what_it_lost() {
        let none = Without::default();
        // a new version: macOS has forgotten Accessibility
        let updated = Checks { pasting: false, ..SET_UP };
        assert!(shows_at_launch(true, updated, none));
        assert_eq!(steps(updated, false), [Step::Pasting, Step::TryIt]);
        // another copy: nothing allowed, and no models
        let copy = Checks { microphone: Permission::NotAsked, pasting: false, models: false, ..SET_UP };
        assert!(shows_at_launch(true, copy, none));
        assert_eq!(steps(copy, false), [Step::Models, Step::Microphone, Step::Pasting, Step::TryIt]);
        // what they went on without isn't asked for at every launch
        assert!(!shows_at_launch(true, updated, Without { pasting: true, ..none }));
        assert!(shows_at_launch(true, copy, Without { pasting: true, ..none }), "the microphone is still missing");
        assert!(!shows_at_launch(true, copy, Without { microphone: true, pasting: true }));
        let blocked = Checks { microphone: Permission::Blocked, ..SET_UP };
        assert!(!shows_at_launch(true, blocked, none), "turned off by hand");
        assert!(!shows_at_launch(true, Checks { models: false, ..SET_UP }, none), "Home says how they're coming");
    }

    #[test]
    fn only_whats_missing_is_asked() {
        let checks = Checks { pasting: true, models: true, summaries_asked: true, ..NEW_MAC };
        assert_eq!(
            steps(checks, false),
            [Step::Microphone, Step::TalkKey, Step::MeetingAudio, Step::AiApps, Step::TryIt]
        );
        assert!(!done(Step::Microphone, Checks { microphone: Permission::Blocked, ..SET_UP }));
        assert!(done(Step::TalkKey, NEW_MAC));
        assert!(!done(Step::MeetingAudio, NEW_MAC), "no choice is made for them");
        assert!(done(Step::AiApps, NEW_MAC), "AI apps can be left for later");
    }
}
