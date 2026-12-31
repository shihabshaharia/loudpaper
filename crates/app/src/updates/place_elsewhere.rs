// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Where a new Loudpaper can't put itself in place yet: its page opens instead, and they do it by hand.
// TODO(windows): an installer that's signed, and checked before it's run

use voice_core::versions::Version;

pub const PUT_IN_PLACE: &str = "--put-in-place";

#[derive(Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Trouble {
    Offline,
    Unfit(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Then {
    Nothing,
    Open,
    OpenQuietly,
}

pub fn own() -> Option<Version> {
    Version::parse(env!("CARGO_PKG_VERSION"))
}

pub fn can_get(_: Version) -> bool {
    false
}

pub fn waiting() -> Option<Version> {
    None
}

pub fn tidy() {}

pub fn fetch(_: Version) -> Result<(), Trouble> {
    Err(Trouble::Unfit("not on this system yet".into()))
}

pub fn drop_waiting() {}

pub fn hand_over(_: Then) -> bool {
    false
}

pub fn at_start(_: bool) -> bool {
    false
}

pub fn has_opened() {}

pub fn put_in_place(_: impl Iterator<Item = String>) {}
