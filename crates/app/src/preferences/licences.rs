// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The licences of Loudpaper and of everything inside it, to read in Settings. The same files are in the app's Resources.

use gpui::SharedString;

/// One entry on the Licences page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Licence {
    Loudpaper,
    Others,
    Fonts,
    Speech,
    Summaries,
    Crates,
}

/// A piece of a licence, as it's shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Heading(SharedString),
    Text(SharedString),
}

impl Licence {
    pub const ALL: [Self; 6] =
        [Self::Loudpaper, Self::Others, Self::Fonts, Self::Speech, Self::Summaries, Self::Crates];

    pub fn name(self) -> &'static str {
        match self {
            Self::Loudpaper => "Loudpaper",
            Self::Others => "Code and models from others",
            Self::Fonts => "Fonts",
            Self::Speech => "Speech libraries",
            Self::Summaries => "Summaries",
            Self::Crates => "Rust packages",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Self::Loudpaper => "GNU AGPL v3: free to use, share and change",
            Self::Others => "Yogurt, Hex, the speech and summary models, word lists and logos",
            Self::Fonts => "Hanken Grotesk and Besley",
            Self::Speech => "sherpa-onnx, ONNX Runtime and what’s in them",
            Self::Summaries => "llama.cpp, ggml, OpenSSL and OpenMP",
            Self::Crates => "The open-source building blocks Loudpaper is made with",
        }
    }

    pub fn pieces(self) -> Vec<Piece> {
        match self {
            Self::Loudpaper => {
                [plain(include_str!("../../../../NOTICE")), plain(include_str!("../../../../LICENSE"))].concat()
            }
            Self::Others => [
                marked(include_str!("../../../../THIRD_PARTY_NOTICES.md")),
                titled("Yogurt’s licence", include_str!("../../../../licenses/yogurt-MIT.txt")),
                titled("Hex’s licence", include_str!("../../../../licenses/hex-MIT.txt")),
                titled("Lucide’s licence", include_str!("../../../../licenses/lucide-ISC.txt")),
                titled("CMUdict’s licence", include_str!("../../../core/words/en-sounds.LICENSE")),
                marked(include_str!("../../../../licenses/logos.md")),
            ]
            .concat(),
            Self::Fonts => [
                titled("Hanken Grotesk", include_str!("../../../../licenses/hanken-grotesk-OFL.txt")),
                titled("Besley", include_str!("../../../../licenses/besley-OFL.txt")),
            ]
            .concat(),
            Self::Speech => marked(include_str!("../../../../licenses/NATIVE-LIBRARIES.md")),
            Self::Summaries => summaries(),
            Self::Crates => marked(include_str!("../../../../licenses/THIRD-PARTY-CRATES.md")),
        }
    }
}

/// The programs that write summaries are put in the app when it's packed, and their licences with them.
fn summaries() -> Vec<Piece> {
    let folder = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.parent()?.join("Resources/llama-licences")))
        .unwrap_or_default();
    let pieces: Vec<Piece> = [
        ("llama.cpp", "llama.cpp-LICENSE"),
        ("ggml", "ggml-LICENSE"),
        ("OpenSSL", "openssl-LICENSE.txt"),
        ("LLVM OpenMP", "libomp-LICENSE.txt"),
    ]
    .into_iter()
    .filter_map(|(name, file)| Some(titled(name, &std::fs::read_to_string(folder.join(file)).ok()?)))
    .flatten()
    .collect();
    if pieces.is_empty() {
        return vec![Piece::Text("This copy of Loudpaper came without the programs that write summaries.".into())];
    }
    pieces
}

fn titled(name: &'static str, text: &str) -> Vec<Piece> {
    let mut pieces = vec![Piece::Heading(name.into())];
    pieces.extend(plain(text));
    pieces
}

/// Text as it is, in paragraphs, so only those in view are drawn.
fn plain(text: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    for line in text.lines().map(str::trim_end).chain([""]) {
        if !line.is_empty() {
            lines.push(line);
        } else if !lines.is_empty() {
            pieces.push(Piece::Text(lines.join("\n").into()));
            lines.clear();
        }
    }
    pieces
}

/// Markdown, without its marks. What's fenced off is a licence's own text, left as it is.
fn marked(text: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut said = String::new();
    let mut fence: Option<(&str, Vec<&str>)> = None;
    fn end(said: &mut String, pieces: &mut Vec<Piece>) {
        if !said.is_empty() {
            pieces.push(Piece::Text(std::mem::take(said).into()));
        }
    }
    for line in text.lines() {
        let ticks = &line[..line.len() - line.trim_start_matches('`').len()];
        if let Some((mark, inside)) = &mut fence {
            if line == *mark {
                pieces.extend(plain(&inside.join("\n")));
                fence = None;
            } else {
                inside.push(line);
            }
        } else if ticks.len() >= 3 {
            end(&mut said, &mut pieces);
            fence = Some((ticks, Vec::new()));
        } else if line.starts_with('#') {
            end(&mut said, &mut pieces);
            pieces.push(Piece::Heading(unmarked(line.trim_start_matches('#').trim()).into()));
        } else if line.trim().is_empty() {
            end(&mut said, &mut pieces);
        } else if let Some(row) = line.strip_prefix('|') {
            if row.chars().all(|c| matches!(c, '|' | '-' | ' ' | ':')) {
                continue;
            }
            let cells: Vec<_> = row.trim_end().trim_end_matches('|').split('|').map(str::trim).collect();
            if !said.is_empty() {
                said.push('\n');
            }
            said.push_str(&unmarked(&cells.join(": ")));
        } else {
            let item = line.strip_prefix("- ");
            if !said.is_empty() {
                said.push(if item.is_some() { '\n' } else { ' ' });
            }
            if item.is_some() {
                said.push_str("• ");
            }
            said.push_str(&unmarked(item.unwrap_or(line).trim()));
        }
    }
    end(&mut said, &mut pieces);
    if let Some((_, inside)) = fence {
        pieces.extend(plain(&inside.join("\n")));
    }
    pieces
}

/// A line without bold, code, anchors, and where its links go.
fn unmarked(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find(['[', '<']) {
        out.push_str(&rest[..at]);
        let from = &rest[at..];
        let link = from.strip_prefix('[').and_then(|inside| {
            let (label, after) = inside.split_once("](")?;
            let (_, after) = after.split_once(')')?;
            (!label.contains(']')).then_some((label, after))
        });
        if let Some((label, after)) = link {
            out.push_str(label);
            rest = after;
        } else if let Some((_, after)) = from.strip_prefix("<a id=").and_then(|a| a.split_once("</a>")) {
            rest = after;
        } else {
            out.push_str(&from[..1]);
            rest = &from[1..];
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace('`', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(licence: Licence) -> String {
        let text = |piece: Piece| match piece {
            Piece::Heading(text) | Piece::Text(text) => text.to_string(),
        };
        licence.pieces().into_iter().map(text).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn takes_off_the_marks_and_leaves_licences_as_they_are() {
        let pieces = marked(
            "# <a id=\"text-1\"></a>Text 1: `MIT`\n\nSee [the list](x.md) [sic]\nand **more**.\n- one\n- two\n\n\
             | Part | Licence |\n| --- | --- |\n| A | MIT |\n\n```text\n# Not a heading [a](b)\n  kept\n\nend\n```\n",
        );
        let text = |text: &'static str| Piece::Text(text.into());
        assert_eq!(
            pieces,
            [
                Piece::Heading("Text 1: MIT".into()),
                text("See the list [sic] and more.\n• one\n• two"),
                text("Part: Licence\nA: MIT"),
                text("# Not a heading [a](b)\n  kept"),
                text("end"),
            ]
        );
    }

    #[test]
    fn every_licence_is_there_whole() {
        assert!(all(Licence::Loudpaper).contains("GNU AFFERO GENERAL PUBLIC LICENSE"));
        assert!(all(Licence::Loudpaper).trim_end().ends_with("<https://www.gnu.org/licenses/>."));
        assert!(all(Licence::Others).contains("Parakeet TDT 0.6B v2 by NVIDIA: CC BY 4.0"));
        assert!(all(Licence::Fonts).contains("SIL OPEN FONT LICENSE"));
        assert!(all(Licence::Speech).contains("Unicode, Inc."));
        // nothing fenced off is lost: every line of every crate's licence is shown
        let shown = all(Licence::Crates);
        let shown: std::collections::HashSet<&str> = shown.lines().collect();
        let mut fence: Option<&str> = None;
        for line in include_str!("../../../../licenses/THIRD-PARTY-CRATES.md").lines() {
            let ticks = &line[..line.len() - line.trim_start_matches('`').len()];
            match fence {
                Some(mark) if line == mark => fence = None,
                Some(_) => assert!(line.trim().is_empty() || shown.contains(line.trim_end()), "{line}"),
                None if ticks.len() >= 3 => fence = Some(ticks),
                None => {}
            }
        }
    }
}
