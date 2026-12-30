// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Which version of the app is newest, from the feed of releases GitHub keeps for a repository.

use std::fmt;

/// "0.10.2", the newer the greater.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// From "0.1.0" or "v0.1.0", and nothing else: a tag with more to it isn't one to offer.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.').map(|part| {
            let number = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            number.then(|| part.parse().ok()).flatten()
        });
        let version = Self(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The newest version in a repository's `releases.atom`. Only the releases' own ids are read, not what's written about
/// them, where other versions may be named.
pub fn newest(feed: &str) -> Option<Version> {
    feed.split("<id>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</id>"))
        .filter(|(id, _)| id.starts_with("tag:github.com,2008:Repository/"))
        .filter_map(|(id, _)| Version::parse(id.rsplit('/').next()?))
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn newer_is_by_number_not_by_letter() {
        assert!(version("v0.1.1") > version("0.1.0"));
        assert!(version("0.10.0") > version("0.9.9"));
        assert!(version("1.0.0") > version("0.99.99"));
        assert_eq!(version("v0.1.0"), version("0.1.0"));
        assert_eq!(version("v0.10.2").to_string(), "0.10.2");
    }

    #[test]
    fn anything_else_is_no_version() {
        for text in ["", "v", "0.1", "0.1.0.1", "v0.2.0-pre", "nightly", "0..1", "0.+1.0", "0.1.99999999999", "vv0.1.0"]
        {
            assert_eq!(Version::parse(text), None, "{text}");
        }
    }

    #[test]
    fn the_newest_in_a_feed() {
        let entry =
            |tag: &str| format!("<entry><id>tag:github.com,2008:Repository/12/{tag}</id><title>x</title></entry>");
        let feed = |tags: &[&str]| {
            let entries: String = tags.iter().map(|tag| entry(tag)).collect();
            format!("<feed><id>tag:github.com,2008:https://github.com/a/b/releases</id>{entries}</feed>")
        };
        // in the order they were published, a fix to an older one last
        assert_eq!(newest(&feed(&["v0.1.2", "nightly", "v0.10.0", "v0.9.0"])), Some(version("0.10.0")));
        assert_eq!(newest(&feed(&[])), None, "nothing out yet");
        assert_eq!(newest("Not Found"), None);
        let named = feed(&["v0.1.0"]) + "<content>&lt;id&gt;v9.0.0 <id>elsewhere/v8.0.0</id></content>";
        assert_eq!(newest(&named), Some(version("0.1.0")), "one only written about doesn't count");
    }
}
