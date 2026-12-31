// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Which letters Bangla and Hindi are typed in, everywhere and app by app.
//!
//! Unicode is what nearly every app reads today. Some older ones, and a lot of print and design work in Bangladesh and
//! India, use fonts built on an older scheme, where Latin letters are drawn as Bangla or Devanagari ones: Bijoy (for
//! SutonnyMJ and its family) and Kruti Dev. There, Unicode text shows as boxes or comes out wrong, so a person can ask
//! for that scheme in an app such as Illustrator and keep Unicode in Photoshop.
//!
//! Or in English letters, as most people type Hindi and Bangla in chats ("lekin kal subah", "ami ekhon"), for those
//! who speak it but don't read its script.
//!
//! Turning Unicode into Bijoy or Kruti Dev is still to be built: until it is, those are typed in Unicode.

/// How a script's letters are typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Unicode,
    /// Bangla in Bijoy's scheme, for SutonnyMJ and the fonts like it.
    Bijoy,
    /// Hindi in Kruti Dev's scheme.
    KrutiDev,
    /// In English letters, as typed in chats ([`crate::roman`]).
    Roman,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Unicode => "unicode",
            Self::Bijoy => "bijoy",
            Self::KrutiDev => "krutidev",
            Self::Roman => "roman",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        [Self::Unicode, Self::Bijoy, Self::KrutiDev, Self::Roman].into_iter().find(|f| f.name() == word.trim())
    }

    /// Whether this app can turn Unicode into it yet.
    pub fn is_built(self) -> bool {
        matches!(self, Self::Unicode | Self::Roman)
    }
}

/// The formats for one app, where they differ from the usual ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppOutput {
    /// As macOS names it in the menu bar: "Adobe Illustrator 2026".
    pub app: String,
    pub bangla: Format,
    pub hindi: Format,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Outputs {
    pub bangla: Format,
    pub hindi: Format,
    pub apps: Vec<AppOutput>,
}

impl Outputs {
    /// The formats for Bangla and Hindi in `app`.
    pub fn for_app(&self, app: &str) -> (Format, Format) {
        self.apps.iter().find(|a| a.app == app).map_or((self.bangla, self.hindi), |a| (a.bangla, a.hindi))
    }

    /// Adds `app` with the usual formats, if it isn't there yet.
    pub fn add_app(&mut self, app: &str) {
        if !app.is_empty() && !self.apps.iter().any(|a| a.app == app) {
            self.apps.push(AppOutput { app: app.to_string(), bangla: self.bangla, hindi: self.hindi });
        }
    }

    pub fn remove_app(&mut self, app: &str) {
        self.apps.retain(|a| a.app != app);
    }

    /// Reads one line of the settings file. False if it isn't about output.
    pub(crate) fn read_line(&mut self, key: &str, value: &str) -> bool {
        match key {
            "bangla output" => Format::parse(value).map(|f| self.bangla = f).is_some(),
            "hindi output" => Format::parse(value).map(|f| self.hindi = f).is_some(),
            _ => {
                let Some(app) = key.strip_prefix("output in ").map(str::trim).filter(|a| !a.is_empty()) else {
                    return false;
                };
                let mut entry = AppOutput { app: app.to_string(), bangla: self.bangla, hindi: self.hindi };
                for part in value.split(',') {
                    match part.split_whitespace().collect::<Vec<_>>()[..] {
                        ["bangla", format] => match Format::parse(format) {
                            Some(f) => entry.bangla = f,
                            None => return false,
                        },
                        ["hindi", format] => match Format::parse(format) {
                            Some(f) => entry.hindi = f,
                            None => return false,
                        },
                        _ => return false,
                    }
                }
                self.remove_app(app);
                self.apps.push(entry);
                true
            }
        }
    }

    /// The settings file's lines, leaving out what is as it comes.
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.bangla != Format::Unicode {
            lines.push(format!("bangla output = {}", self.bangla.name()));
        }
        if self.hindi != Format::Unicode {
            lines.push(format!("hindi output = {}", self.hindi.name()));
        }
        for a in &self.apps {
            lines.push(format!("output in {} = bangla {}, hindi {}", a.app, a.bangla.name(), a.hindi.name()));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_app_can_have_its_own() {
        let mut outputs = Outputs::default();
        outputs.add_app("Adobe Illustrator");
        outputs.apps[0].bangla = Format::Bijoy;
        outputs.add_app("Adobe Illustrator");
        assert_eq!(outputs.apps.len(), 1, "once");
        assert_eq!(outputs.for_app("Adobe Illustrator"), (Format::Bijoy, Format::Unicode));
        assert_eq!(outputs.for_app("Adobe Photoshop"), (Format::Unicode, Format::Unicode));
        outputs.hindi = Format::KrutiDev;
        assert_eq!(outputs.for_app("Adobe Photoshop"), (Format::Unicode, Format::KrutiDev));
        outputs.remove_app("Adobe Illustrator");
        assert!(outputs.apps.is_empty());
    }

    #[test]
    fn lines_read_back_the_same() {
        let mut outputs = Outputs { bangla: Format::Bijoy, hindi: Format::Roman, ..Outputs::default() };
        outputs.add_app("Microsoft Word");
        outputs.apps[0].hindi = Format::KrutiDev;
        outputs.add_app("Slack");
        outputs.apps[1].bangla = Format::Roman;
        let mut read = Outputs::default();
        for line in outputs.lines() {
            let (key, value) = line.split_once('=').unwrap();
            assert!(read.read_line(key.trim(), value.trim()), "{line}");
        }
        assert_eq!(read, outputs);
        assert!(!read.read_line("output in Word", "bangla comic sans"), "an unknown format isn't guessed at");
        assert!(Outputs::default().lines().is_empty(), "nothing written while all is Unicode");
    }
}
