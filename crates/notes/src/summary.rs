// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/main/notes/enhance.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).
// Its tests are ported from app/test/enhance.test.ts.

//! A meeting's summary: its transcript written up by the model as Markdown notes, a "## " section a topic, then the
//! next steps. A meeting too long for the model is summarised a part at a time first, and the notes written from
//! those. Prompts go to the model and are never translated.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::Error;
use crate::engine::{Engine, Message, guess};
use crate::meeting::{Meeting, Said};
use crate::promise::shown;

/// Room left for the notes themselves.
pub const NOTES_TOKENS: usize = 2048;
/// Each part's summary of a long meeting.
pub const SUMMARY_TOKENS: usize = 700;
/// The list of facts written before the notes.
pub const FACTS_TOKENS: usize = 700;
/// A long meeting is read in parts of at most this: smaller parts keep more detail.
pub const MAX_PART_TOKENS: usize = 12_000;

/// "You: …" for the microphone, "Speaker 2: …" or "Them: …" for the other side: one line a turn, in order.
pub fn transcript_text(lines: &[Said]) -> String {
    let mut turns: Vec<(&str, String)> = Vec::new();
    for l in lines {
        match turns.last_mut() {
            Some((who, text)) if *who == l.who => {
                text.push(' ');
                text.push_str(&l.text);
            }
            _ => turns.push((&l.who, l.text.clone())),
        }
    }
    turns.iter().map(|(who, text)| format!("{who}: {text}")).collect::<Vec<_>>().join("\n")
}

/// The lines without a lone word opening what the unnamed other side says ("Hello.", or a name it was misheard as): the
/// model took one such word for their name, and used it all through the notes.
fn without_opening_word(lines: &[Said]) -> Vec<Said> {
    let mut lines = lines.to_vec();
    if let Some(first) = lines.iter_mut().find(|l| l.who == "Them") {
        let text = first.text.trim_start();
        let end = text
            .find(['.', '!', '?', '।', '\n'])
            .map_or(text.len(), |at| at + text[at..].chars().next().map_or(0, char::len_utf8));
        let (opening, rest) = text.split_at(end);
        if opening.split_whitespace().count() == 1 && (rest.is_empty() || rest.starts_with(char::is_whitespace)) {
            first.text = rest.trim_start().to_string();
        }
    }
    lines.retain(|l| !l.text.trim().is_empty());
    lines
}

/// The most of what someone typed that a prompt holds, in characters: about 1,300 words.
const TYPED_LONGEST: usize = 8_000;

/// What the person typed themselves, as a prompt has it after the transcript; empty for nothing.
pub fn typed_text(typed: &[String]) -> String {
    let mut room = TYPED_LONGEST;
    let fits = |line: &&String| {
        let left = room.checked_sub(line.chars().count());
        room = left.unwrap_or(0);
        left.is_some()
    };
    let lines: Vec<String> = typed.iter().take_while(fits).map(|line| format!("- {line}")).collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("Notes \"You\" typed during the meeting, in their own words:\n<typed>\n{}\n</typed>", lines.join("\n"))
}

/// How every prompt that reads a whole transcript starts (the notes, and a question about one meeting), the
/// transcript right after it, so the model can keep it read from one to the next.
pub const TRANSCRIPT_HEAD: &str = "Here is the transcript of a meeting. Each line starts with who said it: \"You\" is \
the person who recorded it, a name is someone on the call, and \"Them\" is the other side of the call when no name is \
known. \"Audio\" is an uploaded recording with no identified speakers. What to do with it comes after it.\n<transcript>\n";

/// The rule about people. unnamed: the transcript has lines from "Them"; voices: it has "Speaker 1", "Speaker 2"…
/// Each is said only when the transcript has such lines: words about labels it doesn't have invite the model to use them.
pub fn people_rule_for(unnamed: bool, voices: bool) -> String {
    format!(
        "- People: use their names when known, and \"You\" for the person these notes are for.{} \"Audio\" labels an \
         unidentified recording, not a person.{} Never make up a name.",
        if unnamed {
            " \"Them\" is not a name: write who they are in plain words (\"the client\", \"the other person\"), or leave \
             out who said it. A name heard in the talk is theirs only if \"You\" called them by it."
        } else {
            ""
        },
        if voices {
            " \"Speaker 1\", \"Speaker 2\"… are voices told apart by sound, not names: one person each for the whole \
             meeting. Keep the label; never guess which invited person it is."
        } else {
            ""
        },
    )
}

/// For answers across meetings, which may have either kind of line.
pub fn people_rule() -> String {
    people_rule_for(true, true)
}

static THEM_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^Them: ").unwrap());
static SPEAKER_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^Speaker \d+: ").unwrap());
static YOU_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^You: ").unwrap());

/// A room whose voices were told apart and none is "You".
pub fn no_you_in(transcript: &str) -> bool {
    SPEAKER_LINE.is_match(transcript) && !YOU_LINE.is_match(transcript)
}

#[derive(Clone, Debug, Default)]
pub struct PromptInput<'a> {
    pub title: &'a str,
    pub transcript: &'a str,
    /// The language to write in; empty for the transcript's own.
    pub language: &'a str,
    /// How long the meeting was.
    pub minutes: Option<f64>,
    /// The transcript is notes on the parts of a long meeting.
    pub parts: bool,
    /// Everyone was heard on the one microphone: every line says "You" whoever spoke.
    pub one_mic: bool,
    /// Voices told apart and none is "You" (worked out from the transcript when None).
    pub no_you: Option<bool>,
    /// The facts the model listed from the transcript first ([`facts_prompt`]); empty for none.
    pub facts: &'a str,
    /// The others the calendar invited; none when it wasn't a calendar event.
    pub invited: &'a [String],
    /// End with a list of who will do what.
    pub steps: bool,
    /// What the person typed themselves, from [`typed_text`]; empty for nothing.
    pub typed: &'a str,
    /// The summary of the last meeting like this one; empty for none.
    pub last_time: &'a str,
}

/// Said in every pass that reads the transcript: what a phone, a TV or another tab played is written down with the rest.
const NOT_THE_MEETING: &str = "The microphone and the computer also pick up sound that isn't the meeting: a video, a \
film, a song, an advert, a game, the news, or a voice assistant answering. It can be under any label, \"You\" too. Tell \
it by what it says: it speaks to viewers or listeners, advertises to everyone, acts out a scene, or reads out the \
weather or a timer, and nobody in the meeting answers it. Leave all of it out, and don't mention that it was there. When people talk about a video they \
watched together, what they say about it stays.";

/// What comes after the transcript in the pass that lists its facts, before the notes are written. A small model
/// writing notes straight from a transcript, the more so one half in Hindi, missed plans, fixes and names.
pub fn facts_ask(language: &str) -> String {
    let lang = if language.is_empty() { "the language most of the transcript is in" } else { language };
    format!(
        "Before anything is written up, list the facts in this meeting that matter for the work. One short \"- \" \
         line each, in {lang}, in the order they came up:\n\
         - each problem someone raised, and what exactly is wrong\n\
         - what is already done or fixed, and when (\"fixed yesterday\")\n\
         - what someone said they will do: who, with whom, and when (\"today\", \"tomorrow\")\n\
         - what was decided or agreed\n\
         - what was shown or tried, and what people thought of it\n\
         - what a customer or someone else wants or needs, and why\n\
         - names of people, customers, products and tools, and numbers, as said\n\
         Lines in Hindi or Bangla written in English letters matter as much as English ones. Write what was meant, \
         in your own words: never quote the transcript. \
         Say who each fact is about, by the name or label the transcript uses. Leave out greetings, small talk, \
         personal chat and polite closings. {NOT_THE_MEETING} Only what was said: never guess or make anything up. Nothing else: no \
         heading, no introduction."
    )
}

/// The facts pass's prompt: the transcript, as the notes' own prompt starts, then [`facts_ask`].
pub fn facts_prompt(transcript: &str, language: &str) -> String {
    format!("{TRANSCRIPT_HEAD}{transcript}\n</transcript>\n\n{}", facts_ask(language))
}

/// What stays the same comes first (the transcript, which only grows), then the meeting, then how to write.
pub fn summary_prompt(i: &PromptInput) -> String {
    let lang = if i.language.is_empty() { "the language most of the transcript is in" } else { i.language };
    let no_you = i.no_you.unwrap_or_else(|| no_you_in(if i.parts { "" } else { i.transcript }));
    let mut p: Vec<String> = Vec::new();
    if i.parts {
        p.push(
            "You will write the notes for a meeting that just ended. It was long, so here are notes on each part \
                of it, in order, written from its transcript (\"You\" is the person these notes are for):"
                .into(),
        );
        p.extend(["<transcript>".into(), i.transcript.into(), "</transcript>".into()]);
    } else {
        p.extend([format!("{TRANSCRIPT_HEAD}{}", i.transcript), "</transcript>".into()]);
    }
    if !i.facts.trim().is_empty() {
        p.push(String::new());
        p.push(
            "The facts already listed from it, so that none is missed (where they differ, the transcript is right):"
                .into(),
        );
        p.extend(["<facts>".into(), i.facts.trim().into(), "</facts>".into()]);
    }
    if !i.typed.is_empty() {
        p.push(String::new());
        p.push(i.typed.into());
        p.push(
            "What they typed is what mattered to them: give those points their place, with what was said about them."
                .into(),
        );
    }
    if !i.last_time.is_empty() {
        p.push(String::new());
        p.push(
            "Notes of the last meeting like this one. They're only to understand this one by: how names and products \
             are spelled, and what is meant by \"that\" or \"the same issue\". None of it was said this time: never \
             write anything from them that isn't in the transcript above."
                .into(),
        );
        p.extend(["<last_time>".into(), i.last_time.into(), "</last_time>".into()]);
    }
    p.push(String::new());
    p.push(format!(
        "Write the notes for this meeting, which just ended, for \"You\" to read later: the work that was talked \
         about{}.",
        if i.steps { ", what was decided, and who will do what" } else { " and what was decided" }
    ));
    p.push(String::new());
    p.push(format!("Meeting: {}", if i.title.is_empty() { "Untitled" } else { i.title }));
    let known = if i.invited.is_empty() { "People invited: not known." } else { "" };
    let you = if no_you { "" } else { "\"You\" is the person these notes are for." };
    p.extend(
        [known, you].iter().filter(|said| !said.is_empty()).map(|said| said.to_string()).reduce(|a, b| a + " " + &b),
    );
    if no_you {
        p.push(
            "Nobody in this transcript is \"You\": everyone was heard on one microphone and has a \"Speaker\" \
                label, the person these notes are for too. Never write \"You\" for who said or will do something; \
                use the voice's label."
                .into(),
        );
    }
    if i.one_mic {
        p.push(
            "Nothing came from a call: everyone in the room was heard on one microphone, so every line says \
                \"You\" whoever spoke. If several people talked, credit something to \"You\" only when the line \
                itself makes clear who said it, and otherwise leave out who said it."
                .into(),
        );
    }
    if !i.invited.is_empty() {
        p.push(format!(
            "Invited: {}. Speech recognition misspells names: where the transcript has a name that sounds like one of \
             these, write it as spelled here. Not everyone invited came, and others may have; a \"Speaker\" label \
             stays a label, as nothing here says which voice is whose.",
            i.invited.join(", ")
        ));
    }
    if let Some(m) = i.minutes {
        let m = m.round().max(1.0) as u64;
        p.push(format!("Length: about {m} minute{}.", if m == 1 { "" } else { "s" }));
    }
    p.push(String::new());
    p.push("How to write them, so they read at a glance:".into());
    p.push(format!("- Write in {lang}, headings too."));
    // notes on the parts of a long meeting may say "Them" too, and a count with no transcript yet allows for the longer rule
    let open = i.parts || i.transcript.is_empty();
    p.push(people_rule_for(open || THEM_LINE.is_match(i.transcript), open || SPEAKER_LINE.is_match(i.transcript)));
    p.extend(
        [
            "- Markdown only. Start right away with the first \"## \" topic: no title, no introduction, nothing \
             after the last bullet.",
            "- Notes are about the work: customers, deals and prices, numbers, plans, problems, launches, what each \
             person is working on, what was decided. Leave out what was off topic: small talk, greetings, weekends \
             and trips, hobbies, side projects, jokes, gear, errands and other personal chat, and talk about the \
             call itself. Something personal goes in only if the meeting was about it.",
            "- One \"## \" section per topic, most important first, each named after what it is about in a few \
             specific words (like \"Pricing for Acme renewal\" or \"Desktop app launch\", never \"Discussion\", \
             \"Updates\" or \"Topic 1\"). Bring together what was said about one topic at different times. When \
             people took turns giving their own updates, a section per person, like \"## Maya's updates\", works \
             well.",
            "- Under each topic, \"- \" bullets with real substance: what was said, found, proposed or decided, and \
             why. Keep the concrete details: names of customers and companies, numbers, prices, dates, tools, and \
             who said it when that matters. A bullet is one full point of up to about 20 words, starting with the \
             point (never \"The team discussed\"). More detail goes in \"  - \" bullets under it.",
            "- A decision or an open question goes in its topic, said plainly (\"Decided: no paid placements for \
             now\"). Write \"Decided:\" only when the transcript has someone clearly deciding or agreeing to it, and \
             never a \"Decided:\" line saying nothing was decided.",
            "- Copy numbers, amounts, dates and durations exactly as said. A figure given as a guess (\"about\", \
             \"roughly\", \"I think\") stays a guess.",
            "- Abbreviations and acronyms stay as said (like \"QBR\"); never turn one into a person.",
            "- Cover the whole meeting, the end as well. A short meeting gets fewer sections, not thinner ones.",
            "- Keep what is already done or fixed apart from what is still to do, and a plan with who will do it, \
             with whom and when.",
            "- **Bold** rarely: a deadline, a big number or a key term, a few times in all.",
            "- Use only what was said or typed. Never make anything up.",
        ]
        .map(String::from),
    );
    p.push(format!("- {NOT_THE_MEETING}"));
    p.push(format!("- Say what was meant in {lang}: never copy lines of the transcript into the notes in quotes."));
    if i.steps {
        p.push(format!(
        "- Last, \"## Next steps\" (in {lang}) only if someone said they would do something after the meeting: one \
         bullet each, as \"- **Name:** what they will do, by when\" (when only if it was said),{} plain words for \
         someone without a name, like \"**The designer:**\". Leave out jokes, personal errands, polite closings (\"let me \
         know if anything comes up\") and what was already done during the meeting. Otherwise leave the section out.",
        if no_you { "" } else { " \"**You:**\" for the person these notes are for," }
    ));
    } else {
        p.push("- No list of next steps, tasks or action items.".into());
    }
    p.extend(
        [
            "",
            "The shape, with made-up placeholders:",
            "## <topic>",
            "- <point>",
            "  - <detail>",
            "## <topic>",
            "- <point>",
        ]
        .map(String::from),
    );
    if i.steps {
        p.extend(["## Next steps", "- **<Name>:** <task>, by <when>"].map(String::from));
    }
    p.join("\n")
}

/// How part n's summary prompt starts, its transcript right after.
pub fn part_head(n: usize) -> String {
    format!("Here is part {n} of a long meeting's transcript. \"You\" is the person taking notes.\n<transcript>\n")
}

pub fn part_prompt(part: &str, n: usize, language: &str) -> String {
    let lang = if language.is_empty() { "the language the transcript is in" } else { language };
    [
        format!("{}{part}", part_head(n)),
        "</transcript>".into(),
        String::new(),
        format!(
            "Write compact notes on this part only, in {lang}: every topic discussed with its concrete details \
             (numbers, dates, names, tools, examples), what was decided, open questions, and who agreed to do what \
             (by name, \"You\" for the person taking notes). {NOT_THE_MEETING}"
        ),
        "Short \"- \" bullets grouped under a \"### \" line naming the topic. Nothing else: no introduction, no \
         closing line."
            .into(),
    ]
    .join("\n")
}

/// Cuts a transcript ("Name: words" a line) into pieces of at most max_tokens, only between turns. A single turn
/// longer than that is cut between sentences, each piece starting with who said it.
pub fn split_for_context(transcript: &str, max_tokens: usize, count: &dyn Fn(&str) -> usize) -> Vec<String> {
    if count(transcript) <= max_tokens {
        return vec![transcript.to_string()];
    }
    let turns: Vec<String> = transcript
        .split('\n')
        .flat_map(|t| if count(t) <= max_tokens { vec![t.to_string()] } else { cut_turn(t, max_tokens, count) })
        .collect();
    let mut pieces = Vec::new();
    let (mut cur, mut size): (Vec<String>, usize) = (Vec::new(), 0);
    for t in turns {
        // +1 for the line break between turns
        let n = count(&t) + 1;
        if !cur.is_empty() && size + n > max_tokens {
            pieces.push(cur.join("\n"));
            cur.clear();
            size = 0;
        }
        cur.push(t);
        size += n;
    }
    if !cur.is_empty() {
        pieces.push(cur.join("\n"));
    }
    pieces
}

static WHO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([^:]{1,60}: )([\s\S]*)$").unwrap());
static SENTENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^.!?。！？]+[.!?。！？]*\s*").unwrap());

pub fn cut_turn(turn: &str, max_tokens: usize, count: &dyn Fn(&str) -> usize) -> Vec<String> {
    let (who, words) =
        WHO.captures(turn).map_or(("", turn), |c| (c.get(1).unwrap().as_str(), c.get(2).unwrap().as_str()));
    let mut sentences: Vec<&str> = SENTENCE.find_iter(words).map(|m| m.as_str()).collect();
    if sentences.is_empty() {
        sentences.push(words);
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    for s in sentences {
        let next = format!("{cur}{s}");
        if !cur.is_empty() && count(&format!("{who}{}", next.trim())) > max_tokens {
            out.push(format!("{who}{}", cur.trim()));
            cur = s.to_string();
        } else {
            cur = next;
        }
    }
    if !cur.trim().is_empty() {
        out.push(format!("{who}{}", cur.trim()));
    }
    out
}

static STRUCTURE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(#{1,6}\s|[-*+]\s|\d+[.)]\s)").unwrap());
static INDENTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s{2,}\S").unwrap());

/// What the model wrote, without a "Here are your notes" first line, code fences, a closing remark after the last
/// bullet, or blank lines.
pub fn tidy_notes(md: &str) -> String {
    let md = md.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> =
        md.split('\n').filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with("```")).collect();
    let Some(first) = lines.iter().position(|l| STRUCTURE.is_match(l)) else {
        return lines.join("\n").trim().to_string();
    };
    let mut last = lines.len() - 1;
    while last > first && !STRUCTURE.is_match(lines[last]) && !INDENTED.is_match(lines[last]) {
        last -= 1;
    }
    lines[first..=last].join("\n").trim().to_string()
}

/// A "- **Name:** task" bullet.
static OWNER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*[-*]\s+\*\*[^*\n]+:\*\*").unwrap());
static SECTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^## ").unwrap());

/// How the next-steps pass's prompt starts.
pub const FOLLOW_UP_HEAD: &str = "Now go through the transcript above again";

/// A pass of its own for the next steps, after the notes: written alongside everything else, they missed most of
/// what people said they would do. It reads the transcript again for nothing but that.
fn follow_up_prompt(language: &str, no_you: bool) -> String {
    format!(
        "{FOLLOW_UP_HEAD}, from start to end, looking only for what will be done after this meeting. Write only the \
         \"## Next steps\" section (heading in {}): one bullet for each thing someone said would be done after the \
         meeting: a promise (\"I'll send...\", \"we will...\"), a request someone agreed to, or a follow-up, call or \
         check-in that was set. The name is whoever will do it: the person who said they would, or the person who was \
         asked and agreed. Include a step only when the transcript makes clear who that is; if you are not sure who \
         will do it, leave the step out. Write each as \"- **Name:** what they will do, for whom, by when\", the day \
         or date only if it was said,{} and plain words for who they are for someone without a name (\"Them\" is not \
         a name). Leave out what was already done during the meeting, ideas nobody agreed to do, general advice, and \
         polite closings (\"let me know if anything comes up\", \"talk soon\"). \
         If nothing is to be done after the meeting, answer only NONE. Nothing else.",
        if language.is_empty() { "the same language" } else { language },
        if no_you {
            " the voice's \"Speaker\" label for a voice with no name (nobody here is \"You\")"
        } else {
            " \"You\" for the person these notes are for"
        }
    )
}

fn next_steps_prompt(language: &str, no_you: bool) -> String {
    format!(
        "Now write only the \"## Next steps\" section (heading in {}): one bullet per thing someone will do after the \
         meeting, as \"- **Name:** what they will do, by when\" (the when only if it was said),{} and plain words for \
         who they are for someone without a name (\"Them\" is not a name). Leave out polite closings (\"let me know \
         if anything comes up\"). If nobody is to do anything, answer only NONE. Nothing else.",
        if language.is_empty() { "the same language" } else { language },
        if no_you {
            " the voice's \"Speaker\" label for a voice with no name (nobody here is \"You\")"
        } else {
            " \"You\" for the person these notes are for"
        }
    )
}

/// The notes without their last section when it is a list of next steps (any language: told by its "**Name:**"
/// bullets).
pub fn without_next_steps(md: &str) -> String {
    let start = match md.rfind("\n## ") {
        Some(at) => Some(at + 1),
        None => md.starts_with("## ").then_some(0),
    };
    match start {
        Some(start) if OWNER.is_match(&md[start..]) => md[..start].trim_end().to_string(),
        _ => md.to_string(),
    }
}

/// A next step's owner, and how the section starts in English.
static OWNED_BY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*[-*]\s+\*\*([^*]+):\*\*").unwrap());
static NEXT_STEPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?mi)^## next steps[^\n]*$").unwrap());

/// Whether a next step's owner is someone: a name or label of the transcript's, or part of one ("Riley" for "Riley
/// Chen"), a name someone said, a group, or a person in plain words ("The designer"). The model also writes
/// "**Interviews:** start January 5".
fn is_someone(who: &str, lines: &[Said]) -> bool {
    const PEOPLE: [&str; 12] =
        ["the", "you", "we", "both", "all", "everyone", "everybody", "team", "other", "client", "customer", "speaker"];
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
    };
    let owner = words(who);
    // in other letters than English's there are no capitals to tell a name by
    if who.chars().any(|c| c.is_alphabetic() && !c.is_ascii()) {
        return true;
    }
    if owner.first().is_some_and(|w| PEOPLE.contains(&w.to_lowercase().as_str())) {
        return true;
    }
    let name = |w: &String| w.chars().next().is_some_and(char::is_uppercase);
    owner
        .iter()
        .filter(|w| name(w))
        .any(|w| lines.iter().any(|line| words(&line.who).contains(w) || words(&line.text).contains(w)))
}

/// A polite closing written up as a task: "Let me know if anything comes up", "Check if anything comes up later". The
/// model kept writing these as next steps however it was told not to.
static CLOSING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(if anything (else )?(comes|came) up|if (you|they) need anything|let (me|us|them|him|her|\w+) know if|keep in touch|stay in touch|talk (soon|later)|wait for (further |more |any )?(updates|news))\b").unwrap()
});

/// The notes with only the next steps someone is to do, and none that is only a polite closing. Only where the
/// section is in English: in another language "you" and "the designer" are other words.
fn steps_for_someone(md: &str, lines: &[Said]) -> String {
    let Some(heading) = NEXT_STEPS.find_iter(md).last() else { return md.to_string() };
    let (notes, steps) = md.split_at(heading.end());
    let mut kept = Vec::new();
    let mut keeping = true;
    for line in steps.lines() {
        // an indented detail goes with the step above it
        if let Some(owner) = OWNED_BY.captures(line) {
            keeping = is_someone(&owner[1], lines) && !CLOSING.is_match(line);
        } else if !line.starts_with(' ') {
            keeping = true;
        }
        if keeping {
            kept.push(line);
        }
    }
    let kept = kept.join("\n");
    if kept.trim().is_empty() { md[..heading.start()].trim_end().to_string() } else { format!("{notes}{kept}") }
}

/// How the prompt that has each next step shown starts.
pub const SHOW_HEAD: &str = "Check these next steps against the transcript above";

fn show_prompt(steps: &[&str]) -> String {
    let list: Vec<String> = steps
        .iter()
        .enumerate()
        .map(|(n, step)| format!("{}. {}", n + 1, step.trim_start_matches(['-', '*', ' ']).replace("**", "")))
        .collect();
    format!(
        "{SHOW_HEAD}:\n{}\n\nFor each, copy the one line of the transcript in which that person says they will do it, or \
         agrees to do it, word for word and in the transcript's own language, with the name it starts with. If it was \
         already done during the meeting, or nobody says so, write NONE. Answer with one line each, numbered the same, \
         and nothing else.",
        list.join("\n")
    )
}

/// "by when not specified", "[no specific date mentioned]": the model filling in a date nobody said.
static NO_DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[,;]?\s*(?:by\s+)?[\[(]?\s*(?:by\s+)?(?:(?:when|date|time|deadline)\s+(?:was\s+)?not\s+(?:specified|mentioned|said)|no\s+(?:specific\s+)?(?:date|time|deadline)(?:\s+(?:was\s+)?(?:specified|mentioned|given|said))?)\s*[\])]?",
    )
    .unwrap()
});

/// The notes with only the next steps that `answer`, to [`show_prompt`], shows someone said they'd do. As they were
/// if it isn't an answer at all.
fn shown_steps(md: &str, steps: &[&str], answer: &str, lines: &[Said]) -> String {
    let quote = |n: usize| {
        let number = format!("{n}.");
        answer.lines().find_map(|line| line.trim().strip_prefix(&number)).map(str::trim)
    };
    if (1..=steps.len()).all(|n| quote(n).is_none()) {
        return md.to_string();
    }
    let mut left_out: Vec<&str> = Vec::new();
    for (n, step) in steps.iter().enumerate() {
        let owner = OWNED_BY.captures(step).map_or("", |c| c.get(1).map_or("", |m| m.as_str()));
        if !quote(n + 1).is_some_and(|quote| shown(owner, quote, lines)) {
            left_out.push(step);
        }
    }
    let mut keeping = true;
    let mut kept = Vec::new();
    for line in md.lines() {
        // an indented detail goes with the step above it
        if OWNED_BY.is_match(line) || !line.starts_with(' ') {
            keeping = !left_out.contains(&line);
        }
        if keeping {
            kept.push(if steps.contains(&line) { NO_DATE.replace(line, "").into_owned() } else { line.to_string() });
        }
    }
    // a heading with nothing left under it goes too
    let notes = kept.join("\n");
    match notes.rfind("\n## ") {
        Some(at) if left_out.len() == steps.len() && notes[at + 1..].lines().count() == 1 => {
            notes[..at].trim_end().into()
        }
        _ => notes.trim_end().to_string(),
    }
}

/// The next steps in the notes: the "**Name:**" bullets under "## Next steps", or under the last heading when that is
/// in other letters than English's. A last topic in English may list what people said the same way.
fn steps_in(md: &str) -> Vec<&str> {
    let last = md.rfind("\n## ").map_or(0, |at| at + 1);
    let heading = md[last..].lines().next().unwrap_or_default();
    if !NEXT_STEPS.is_match(heading) && !heading.chars().any(|c| c.is_alphabetic() && !c.is_ascii()) {
        return Vec::new();
    }
    md[last..].lines().filter(|line| OWNED_BY.is_match(line)).collect()
}

/// The next steps in a summary, as who and what: "You", "Send the deck, by Friday".
pub fn next_steps(md: &str) -> Vec<(String, String)> {
    let step = |line: &str| {
        let owner = OWNED_BY.captures(line)?;
        let what = line[owner.get(0)?.end()..].replace("**", "");
        let what = what.trim().trim_end_matches('.');
        let mut letters = what.chars();
        let first = letters.next()?;
        Some((owner[1].trim().to_string(), first.to_uppercase().chain(letters).collect()))
    };
    steps_in(md).into_iter().filter_map(step).collect()
}

/// The notes for one meeting. When the transcript fits the model's context it is read whole; otherwise each part is
/// summarised first and the notes are written from the summaries, in order.
pub fn summarize(engine: &mut dyn Engine, meeting: &Meeting, last: Option<&Meeting>) -> Result<String, Error> {
    write_up(engine, meeting, &last.map(last_time).unwrap_or_default(), NEXT_STEPS_LISTED)
}

/// The most of the last meeting's summary that's read with this one's, in letters: about 400 words.
const LAST_TIME_LONGEST: usize = 2_400;

/// The last meeting's summary, whole lines of it, without the words quoted from it.
fn last_time(last: &Meeting) -> String {
    let mut room = LAST_TIME_LONGEST;
    let summary = last.summary.as_deref().unwrap_or_default();
    let lines = summary.lines().filter(|line| !line.trim_start_matches([' ', '-']).contains(" “"));
    let fits = |line: &&str| {
        let left = room.checked_sub(line.chars().count() + 1);
        room = left.unwrap_or(0);
        left.is_some()
    };
    lines.take_while(fits).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// Whether summaries end with next steps. Off for the first beta: on two real calls, three of the five listed were given
/// to the wrong person.
const NEXT_STEPS_LISTED: bool = false;

static STEPS_HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^#{2,6}\s+(.*\b(next steps|action items|to-?dos)\b.*|\W*(tasks|follow[- ]?ups?)\W*)$").unwrap()
});

/// The notes without a list of next steps the model wrote all the same.
fn without_steps(md: &str) -> String {
    let mut keeping = true;
    let kept: Vec<&str> = md
        .lines()
        .filter(|line| {
            if line.starts_with("## ") || STEPS_HEADING.is_match(line) {
                keeping = !STEPS_HEADING.is_match(line);
            }
            keeping
        })
        .collect();
    let md = kept.join("\n");
    // in another language, told by its bullets
    if steps_in(&md).is_empty() { md.trim_end().to_string() } else { without_next_steps(&md) }
}

fn write_up(engine: &mut dyn Engine, meeting: &Meeting, last_time: &str, listed: bool) -> Result<String, Error> {
    if meeting.lines.is_empty() {
        return Err(Error::NothingSaid(meeting.path.clone()));
    }
    let language = "";
    let mut transcript = transcript_text(&without_opening_word(&meeting.lines));
    // worked out here, from the lines themselves: once a long meeting is notes on its parts there are none to tell by
    let no_you = no_you_in(&transcript);
    let typed = typed_text(&meeting.typed);
    let one_mic = !meeting.one_side && meeting.lines.iter().all(|l| l.who == "You");
    let base = |transcript: &str, parts: bool, facts: &str| -> String {
        summary_prompt(&PromptInput {
            title: &meeting.title,
            transcript,
            language,
            minutes: meeting.minutes(),
            parts,
            one_mic,
            no_you: Some(no_you),
            facts,
            invited: &meeting.invited,
            steps: listed,
            typed: &typed,
            last_time,
        })
    };
    let context = engine.context_size();
    let mut parts = false;
    for _ in 0..3 {
        let overhead = engine.count(&base("", parts, ""));
        if overhead + engine.count(&transcript) + NOTES_TOKENS <= context {
            break;
        }
        let max = (context.saturating_sub(engine.count(&part_prompt("", 1, language)) + SUMMARY_TOKENS + 64))
            .clamp(500, MAX_PART_TOKENS);
        let lines: Vec<&str> = transcript.split('\n').collect();
        let known: HashMap<&str, usize> = lines.iter().map(|l| (*l, engine.count(l))).collect();
        let rest: usize = known.values().map(|n| n + 1).sum();
        // even parts read better than one full part and a scrap
        let target = max.min(rest.div_ceil(rest.div_ceil(max)) + 256);
        let count = |s: &str| known.get(s).copied().unwrap_or_else(|| guess(s));
        let pieces = split_for_context(&transcript, target, &count);
        let mut summaries = Vec::new();
        for (n, piece) in pieces.iter().enumerate() {
            let notes = engine.chat_steady(&[Message::user(part_prompt(piece, n + 1, language))], SUMMARY_TOKENS)?;
            summaries.push(format!("Part {}:\n{}", n + 1, tidy_notes(&notes)));
        }
        transcript = summaries.join("\n");
        parts = true;
    }

    // the facts first, then the notes from the transcript and them. Only with the transcript itself before the model:
    // notes on a long meeting's parts are facts already. A pass that fails, or facts that leave too little room for
    // the notes, and they are written without
    let mut facts = String::new();
    if !parts {
        let listed =
            engine.chat_steady(&[Message::user(facts_prompt(&transcript, language))], FACTS_TOKENS).unwrap_or_default();
        let listed = tidy_notes(&listed);
        if engine.count(&base(&transcript, parts, &listed)) + NOTES_TOKENS <= engine.context_size() {
            facts = listed;
        }
    }
    let prompt = base(&transcript, parts, &facts);
    let mut md = tidy_notes(&engine.chat_steady(&[Message::user(&prompt)], NOTES_TOKENS)?);
    if md.is_empty() {
        return Ok(md);
    }
    if !listed {
        return Ok(them_in_words(&without_steps(&md)));
    }
    let follow_on = |md: &str, ask: String| [Message::user(&prompt), Message::assistant(md), Message::user(ask)];
    // the model sometimes stops before the next steps (it samples): ask for just that part, after what it wrote.
    // Notes with three sections or more and still none had none to give
    if !OWNER.is_match(&md) && SECTION.find_iter(&md).count() < 3 {
        // a pass that fails (the model out of room) leaves the notes as written
        let more = tidy_notes(
            &engine.chat_steady(&follow_on(&md, next_steps_prompt(language, no_you)), 400).unwrap_or_default(),
        );
        // only a real next-steps list is kept; anything else it said is dropped
        if OWNER.is_match(&more) {
            md = format!("{md}\n{more}");
        }
    } else {
        // the next steps again, from a pass that looks for nothing else; theirs replace the ones written with the notes
        let steps = tidy_notes(
            &engine.chat_steady(&follow_on(&md, follow_up_prompt(language, no_you)), 600).unwrap_or_default(),
        );
        if OWNER.is_match(&steps) {
            md = format!("{}\n\n{}", without_next_steps(&md), steps.trim());
        }
    }
    md = steps_for_someone(&md, &meeting.lines);
    let steps = steps_in(&md);
    // only with the transcript itself before the model: notes on a long meeting's parts have no lines to copy
    if !parts && !steps.is_empty() {
        let answer = engine.chat_steady(&follow_on(&md, show_prompt(&steps)), 700).unwrap_or_default();
        md = shown_steps(&md, &steps, &answer, &meeting.lines);
    }
    Ok(them_in_words(&md))
}

/// "Them" with its capital is the label the model was told isn't a name. It writes it as one all the same.
static THEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bThem\b").unwrap());

/// The notes with "The other person" for the label "Them", its capital kept only where a sentence starts.
fn them_in_words(md: &str) -> String {
    THEM.replace_all(md, |c: &regex::Captures| {
        let before = md[..c.get(0).unwrap().start()].trim_end_matches([' ', '*']);
        let starts = before.is_empty() || before.ends_with(['\n', '-', '#', '.', ':', '!', '?']);
        if starts { "The other person" } else { "the other person" }
    })
    .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Fake;
    use std::path::Path;

    /// a word is a token: close enough for tests
    fn words(s: &str) -> usize {
        s.split_whitespace().count()
    }
    fn said(who: &str, at_ms: u64, text: &str) -> Said {
        Said { who: who.into(), at_ms, text: text.into() }
    }
    fn meeting(lines: Vec<Said>) -> Meeting {
        Meeting {
            path: "m.md".into(),
            title: "Sync".into(),
            day: None,
            minute: None,
            lines,
            typed: vec![],
            summary: None,
            one_side: false,
            invited: Vec::new(),
            call: Default::default(),
        }
    }
    fn prompt(transcript: &str) -> String {
        summary_prompt(&PromptInput {
            title: "Zoom call",
            transcript,
            language: "English",
            minutes: Some(4.0),
            steps: true,
            ..Default::default()
        })
    }
    const TRANSCRIPT: &str = "You: Hi Dana, can you hear me?\nThem: Yes, loud and clear.\nMaya Chen: Hello both.";

    #[test]
    fn asks_for_decisions_only_where_someone_decided_exact_numbers_acronyms_as_said_and_only_future_next_steps() {
        let p = prompt(TRANSCRIPT);
        assert!(
            p.contains("Write \"Decided:\" only when the transcript has someone clearly deciding or agreeing to it")
        );
        assert!(p.contains("Copy numbers, amounts, dates and durations exactly as said"));
        assert!(p.contains("never turn one into a person"));
        assert!(p.contains("what was already done during the meeting"));
    }

    #[test]
    fn a_summary_has_no_next_steps() {
        let mut e = Fake::new(|m: &[Message]| {
            if m[0].content.ends_with(&facts_ask("")) {
                return "- Maya will send the deck".into();
            }
            "## Plan\n- Ship it\n## Next steps\n- **Maya:** send the deck\n## Price\n- Up".into()
        });
        assert_eq!(summarize(&mut e, &short(), None).unwrap(), "## Plan\n- Ship it\n## Price\n- Up");
        assert_eq!(e.seen.len(), 2, "the facts and the notes: nothing asks for the steps");
        let asked = &e.seen[1][0].content;
        assert!(!asked.contains("## Next steps") && !asked.contains("who will do what"));
        assert_eq!(without_steps("## A\n- a\n### Action items:\n- **You:** b"), "## A\n- a");
        assert_eq!(without_steps("## দাম\n- কম\n## পরবর্তী পদক্ষেপ\n- **আপনি:** কাল পাঠাবেন"), "## দাম\n- কম");
        assert_eq!(without_steps("## A\n- a\n## Assets and Next Steps\n- You will send it"), "## A\n- a");
        let topics = "## A\n- a\n## Follow-ups to the launch\n- b\n## Ideas\n- **Maya:** likes green";
        assert_eq!(without_steps(topics), topics);
    }

    #[test]
    fn them_is_written_in_words() {
        let md = "## Site\n- Them asked for a logo.\n  - You checked with Them. Them agreed; tell them.\n- Theme: dark\n\
                  - **Them:** send the logo";
        assert_eq!(
            them_in_words(md),
            "## Site\n- The other person asked for a logo.\n  - You checked with the other person. The other person \
             agreed; tell them.\n- Theme: dark\n- **The other person:** send the logo"
        );
    }

    #[test]
    fn a_lone_word_opening_the_unnamed_side_is_left_out() {
        let kept = |lines: &[Said]| transcript_text(&without_opening_word(lines));
        assert_eq!(
            kept(&[said("You", 0, "Hi."), said("Them", 1, "Rileyson. How did it go?"), said("Them", 2, "Friday.")]),
            "You: Hi.\nThem: How did it go? Friday."
        );
        assert_eq!(kept(&[said("Them", 0, "Rileyson."), said("Them", 1, "কেমন আছেন")]), "Them: কেমন আছেন");
        assert_eq!(kept(&[said("Them", 0, "Rileyson.\nHow did it go?")]), "Them: How did it go?");
        for said_whole in ["Riley sent it. Good.", "2.5 percent is fine.", "Loudpaper.app opens now."] {
            assert_eq!(kept(&[said("Them", 0, said_whole)]), format!("Them: {said_whole}"));
        }
        assert_eq!(kept(&[said("Riley Chen", 0, "Hello.")]), "Riley Chen: Hello.", "someone with a name");
    }

    #[test]
    fn the_invited_are_spelled_as_the_calendar_has_them() {
        let invited = ["Riley Chen".to_string(), "Ana Ruiz".to_string()];
        let p = summary_prompt(&PromptInput { transcript: TRANSCRIPT, invited: &invited, ..Default::default() });
        assert!(p.contains("Invited: Riley Chen, Ana Ruiz. Speech recognition misspells names"));
        assert!(!prompt(TRANSCRIPT).contains("Invited:"), "nothing for a meeting that wasn't on the calendar");
        let file = "# Sync\n\n<!-- 1:00 long -->\n<!-- invited: Riley Chen; Ana Ruiz -->\n\n**You** · 0:00\nHi.\n";
        assert_eq!(Meeting::parse(Path::new("x.md"), file, "x").invited, invited);
    }

    #[test]
    fn what_was_typed_and_the_last_meeting_are_read_with_it_after_the_transcript() {
        let mut this = meeting(vec![said("You", 0, "The price is up."), said("Riley", 5_000, "Same issue again.")]);
        this.typed = vec!["Ask about the price".into()];
        let mut last = meeting(vec![said("You", 0, "Hi.")]);
        last.summary = Some("## Price\n- Up in May\n## Next steps\n- **You:** send it\n  - 1:02 “I'll send it”".into());
        let mut e = Fake::new(|_: &[Message]| "## Price\n- Up".into());
        summarize(&mut e, &this, Some(&last)).unwrap();
        let (facts, notes) = (&e.seen[0][0].content, &e.seen[1][0].content);
        assert!(!facts.contains("last_time") && facts.contains(NOT_THE_MEETING), "facts come from this one alone");
        assert!(notes.contains("- Ask about the price") && notes.contains("<last_time>\n## Price\n- Up in May"));
        assert!(!notes.contains("I'll send it") && notes.contains(NOT_THE_MEETING));
        assert!(notes.find("<last_time>").unwrap() > notes.find("</transcript>").unwrap());
        let plain = prompt(TRANSCRIPT);
        assert!(!plain.contains("last_time") && !plain.contains("typed>"));
        assert!(part_prompt("You: Hi.", 1, "").contains(NOT_THE_MEETING));
    }

    #[test]
    fn talk_before_the_others_came_and_after_they_left_is_left_out() {
        use crate::meeting::InCall;
        let turns = "**Them** · 0:05\nBuy one now!\n\n**You** · 1:00\nHi Maya.\n\n**Maya** · 1:20\nHi.\n\n\
                     **Them** · 9:00\nTo the ship!\n";
        let read = |call: &str| Meeting::parse(Path::new("x.md"), &format!("# Sync\n\n{call}\n{turns}"), "x");
        let kept =
            |call: &str| -> Vec<String> { read(call).only_the_call().lines.into_iter().map(|l| l.text).collect() };
        assert_eq!(kept("<!-- the call: 1:10 to 8:00 -->"), ["Hi Maya.", "Hi."], "the turn they came in stays");
        assert_eq!(kept("<!-- the call: 1:10 to - -->"), ["Hi Maya.", "Hi.", "To the ship!"]);
        assert_eq!(kept("").len(), 4);
        assert_eq!(kept("<!-- the call: - to 0:00 -->").len(), 4, "never nothing at all");
        assert_eq!(read("<!-- the call: 61:10 to - -->").call, InCall { from: Some(3_670_000), ..Default::default() });
    }

    #[test]
    fn starts_with_the_transcript_and_puts_nothing_about_the_meeting_before_it() {
        let p = prompt(TRANSCRIPT);
        assert!(p.starts_with(&format!("{TRANSCRIPT_HEAD}{TRANSCRIPT}\n</transcript>\n")));
        assert!(p.find("Zoom call").unwrap() > p.find("</transcript>").unwrap());
        assert!(TRANSCRIPT_HEAD.contains("\"You\"") && TRANSCRIPT_HEAD.contains("\"Them\""));
        assert!(TRANSCRIPT_HEAD.ends_with("<transcript>\n"));
        let unknown = summary_prompt(&PromptInput { transcript: TRANSCRIPT, ..Default::default() });
        assert!(unknown.contains("the language most of the transcript is in"));
    }

    #[test]
    fn leads_with_the_work_leaves_out_what_was_off_topic_and_next_steps_only_when_someone_took_one_on() {
        let p = prompt(TRANSCRIPT);
        let how = &p[p.find("</transcript>").unwrap()..];
        for x in [
            "## Next steps",
            "**",
            "by when",
            "about 4 minutes",
            "Never make anything up",
            "small talk",
            "most important first",
        ] {
            assert!(how.contains(x), "{x}");
        }
        for x in ["## Purpose", "## Outcome"] {
            assert!(!how.contains(x));
        }
        let shape = &how[how.rfind("## <topic>").unwrap()..];
        assert!(shape.find("## <topic>").unwrap() < shape.find("## Next steps").unwrap());
        assert!(Regex::new(r"Next steps[^\n]*only if").unwrap().is_match(how));
        // a short meeting is never told to keep it brief
        for minutes in [1.0, 4.0, 9.0] {
            let p =
                summary_prompt(&PromptInput { transcript: TRANSCRIPT, minutes: Some(minutes), ..Default::default() });
            assert!(!p.contains("brief") && p.contains("fewer sections"));
        }
    }

    #[test]
    fn says_what_them_and_speaker_labels_are_only_when_the_transcript_has_them() {
        let named = prompt("You: Hi Dana.\nDana Smith: Hello. I will send the sketch.");
        assert!(!named.contains("\"Them\" is not a name") && named.contains("use their names when known"));
        assert!(prompt(TRANSCRIPT).contains(&people_rule_for(true, false)));
        let rule = "are voices told apart by sound, not names";
        assert!(!prompt(TRANSCRIPT).contains(rule));
        let voices = prompt("Speaker 1: We ship Tuesday.\nSpeaker 2: Fine by me.");
        assert!(voices.contains(rule) && voices.contains(&people_rule_for(false, true)));
        assert!(prompt("Them: Hello.\nSpeaker 1: Hi.").contains(&people_rule_for(true, true)));
        let parts = summary_prompt(&PromptInput { transcript: "Part 1:\n- x", parts: true, ..Default::default() });
        assert!(parts.contains(rule) && parts.contains("\"Them\" is not a name"));
        assert!(prompt("").contains(rule));
        assert_eq!(people_rule(), people_rule_for(true, true));
    }

    #[test]
    fn a_room_whose_voices_were_told_apart_has_nobody_called_you() {
        let room = prompt("Speaker 1: We ship Tuesday.\nSpeaker 2: I will post the notes after this.");
        assert!(room.contains("Nobody in this transcript is \"You\""));
        assert!(!room.contains("\"**You:**\"") && !room.contains("\"You\" is the person these notes are for."));
        let call = prompt("You: Shall we start?\nSpeaker 1: Yes.\nSpeaker 2: Ready.");
        assert!(!call.contains("Nobody in this transcript is \"You\""));
        assert!(call.contains("\"**You:**\" for the person these notes are for"));
        let one = summary_prompt(&PromptInput { transcript: TRANSCRIPT, one_mic: true, ..Default::default() });
        assert!(one.contains("one microphone") && !prompt(TRANSCRIPT).contains("one microphone"));
        assert!(no_you_in("Speaker 1: Hi.\nSpeaker 2: Hello."));
        assert!(!no_you_in("You: Hi.\nSpeaker 1: Hello."));
        assert!(!no_you_in("You: Hi.\nThem: Hello."));
    }

    #[test]
    fn typed_text_holds_whole_lines_up_to_its_room() {
        let typed = typed_text(&["old photos".into(), "ask Noor".into()]);
        assert!(typed.ends_with("<typed>\n- old photos\n- ask Noor\n</typed>"));
        assert_eq!(typed_text(&[]), "");
        let many = typed_text(&vec!["x".repeat(3_000); 4]);
        assert_eq!(many.matches("- x").count(), 2);
    }

    #[test]
    fn joins_lines_into_turns() {
        let lines = [said("You", 0, "Hi all."), said("You", 0, "Shall we start?"), said("Speaker 2", 2_000, "Sure.")];
        assert_eq!(transcript_text(&lines), "You: Hi all. Shall we start?\nSpeaker 2: Sure.");
    }

    fn turns() -> Vec<String> {
        (0..60)
            .map(|i| {
                let who = if i % 2 == 1 { "You" } else { "Speaker A" };
                format!("{who}: {} end{i}.", vec!["word"; 5 + (i * 7) % 30].join(" "))
            })
            .collect()
    }

    #[test]
    fn split_never_cuts_inside_a_turn_and_every_piece_is_under_the_max() {
        let turns = turns();
        let transcript = turns.join("\n");
        let pieces = split_for_context(&transcript, 120, &words);
        assert!(pieces.len() > 1);
        for p in &pieces {
            assert!(words(p) <= 120);
            assert!(p.split('\n').all(|l| turns.contains(&l.to_string())));
        }
        assert_eq!(pieces.join("\n"), transcript);
        assert_eq!(split_for_context(&transcript, 1_000_000, &words), [transcript]);
    }

    #[test]
    fn a_single_turn_longer_than_the_max_is_cut_at_sentences_keeping_who_said_it() {
        let long = format!(
            "Speaker A: {}",
            (0..20).map(|i| format!("Sentence number {i} here.")).collect::<Vec<_>>().join(" ")
        );
        let pieces = split_for_context(&long, 30, &words);
        assert!(pieces.len() > 1);
        for p in pieces {
            assert!(words(&p) <= 30 && p.starts_with("Speaker A: "));
        }
    }

    #[test]
    fn tidy_drops_blank_lines_a_preamble_code_fences_and_a_closing_remark() {
        assert_eq!(tidy_notes("## A\n\n- b\n\n\n## C\n- d"), "## A\n- b\n## C\n- d");
        assert_eq!(
            tidy_notes(
                "Sure! Here are your notes:\n```markdown\n## Plan\n- Ship it\n```\nLet me know if you need anything else."
            ),
            "## Plan\n- Ship it"
        );
    }

    #[test]
    fn takes_off_only_a_last_section_of_name_bullets() {
        assert_eq!(without_next_steps("## A\n- a\n## Próximos pasos\n- **Ana:** b"), "## A\n- a");
        assert_eq!(without_next_steps("## A\n- a\n## B\n- b"), "## A\n- a\n## B\n- b");
    }

    fn short() -> Meeting {
        meeting(vec![said("You", 0, "We keep the free tier."), said("Speaker 2", 5_000, "Maya will send the deck.")])
    }

    #[test]
    fn the_next_steps_pass_replaces_the_ones_written_with_the_notes_following_on_from_them() {
        let notes = "## Pricing\n- Keep the free tier\n## Next steps\n- **Maya:** send the deck";
        let mut e = Fake::new(|m: &[Message]| {
            if m.last().unwrap().content.starts_with(FOLLOW_UP_HEAD) {
                "## Next steps\n- **Maya:** send the deck to Sam, by Friday\n- **You:** book the follow-up call".into()
            } else {
                notes.into()
            }
        });
        let md = write_up(&mut e, &short(), "", true).unwrap();
        assert_eq!(
            md,
            "## Pricing\n- Keep the free tier\n\n## Next steps\n- **Maya:** send the deck to Sam, by Friday\n- **You:** book the follow-up call"
        );
        // the facts, the notes, then the next steps following on from the notes
        assert_eq!(e.seen[2].len(), 3);
        assert_eq!(e.seen[2][0], e.seen[1][0]);
        assert_eq!(e.seen[2][1], Message::assistant(notes));
    }

    #[test]
    fn the_facts_are_listed_first_and_the_notes_are_written_from_the_transcript_and_them() {
        let facts = "- Maya will send the deck\n- The free tier stays";
        let mut e = Fake::new(|m: &[Message]| {
            if m[0].content.ends_with(&facts_ask("")) {
                facts.into()
            } else {
                "## Pricing\n- Keep the free tier".into()
            }
        });
        summarize(&mut e, &short(), None).unwrap();
        let (listing, notes) = (&e.seen[0][0].content, &e.seen[1][0].content);
        assert!(listing.starts_with(TRANSCRIPT_HEAD) && listing.contains("You: We keep the free tier."));
        let prefix = &listing[..listing.find("</transcript>").unwrap()];
        assert!(notes.starts_with(prefix), "the transcript read once, for both");
        let at = notes.find(facts).unwrap();
        assert!(notes.find("</transcript>").unwrap() < at && at < notes.find("Write the notes").unwrap());
        for x in ["already done or fixed", "with whom", "Hindi or Bangla", "polite closings"] {
            assert!(facts_ask("").contains(x), "{x}");
        }
        // facts too long to leave room for the notes are left out
        let mut e =
            Fake::new(
                |m: &[Message]| {
                    if m[0].content.ends_with(&facts_ask("")) { "fact ".repeat(20_000) } else { "## A\n- a".into() }
                },
            );
        summarize(&mut e, &short(), None).unwrap();
        assert!(!e.seen[1][0].content.contains("<facts>"));
    }

    #[test]
    fn a_next_step_nobody_can_be_shown_to_have_said_goes_and_a_made_up_date_too() {
        let md = "## Site\n- It is slow\n\n## Next steps\n- **Maya:** send the deck, by when not specified\n- **You:** \
                  keep testing\n  - on Monday";
        let lines = [said("Maya", 0, "I'll send the deck."), said("You", 1, "I'm just testing now.")];
        let steps = steps_in(md);
        assert_eq!(steps.len(), 2);
        let answer = "1. Maya: I'll send the deck.\n2. You: I'm just testing now.";
        assert_eq!(
            shown_steps(md, &steps, answer, &lines),
            "## Site\n- It is slow\n\n## Next steps\n- **Maya:** send the deck"
        );
        assert_eq!(
            shown_steps(md, &steps, "1. NONE\n2. NONE", &lines),
            "## Site\n- It is slow",
            "nor an empty heading"
        );
        assert_eq!(shown_steps(md, &steps, "", &lines), md, "no answer: as they were");
        assert!(steps_in("## Price\n- Up\n\n## Ideas\n- **Maya:** likes green").is_empty(), "a topic, not next steps");
        assert_eq!(steps_in("## দাম\n- কম\n\n## পরবর্তী পদক্ষেপ\n- **Maya:** কাল পাঠাবেন").len(), 1);
        for (step, dated) in [
            ("- **You:** fix it, by [no specific date mentioned].", "- **You:** fix it."),
            ("- **You:** fix it by Friday", "- **You:** fix it by Friday"),
            ("- **You:** fix it, by next time", "- **You:** fix it, by next time"),
        ] {
            assert_eq!(NO_DATE.replace(step, ""), dated);
        }
    }

    #[test]
    fn keeps_the_notes_as_written_when_the_pass_finds_nothing_to_do_or_answers_something_else() {
        let notes = "## Pricing\n- Keep the free tier\n## Next steps\n- **Maya:** send the deck";
        for answer in ["NONE", "There are no clear next steps."] {
            let mut e = Fake::new(|m: &[Message]| if m.len() > 1 { answer.to_string() } else { notes.to_string() });
            assert_eq!(write_up(&mut e, &short(), "", true).unwrap(), notes);
        }
    }

    #[test]
    fn notes_without_next_steps_get_them_asked_for_after_what_was_written() {
        let mut e = Fake::new(|m: &[Message]| {
            if m.len() == 1 { "## Plan\n- Ship it".into() } else { "## Next steps\n- **You:** Ship it.".into() }
        });
        assert_eq!(
            write_up(&mut e, &short(), "", true).unwrap(),
            "## Plan\n- Ship it\n## Next steps\n- **You:** Ship it."
        );
        assert!(e.seen[2][2].content.contains("Next steps"));
        // three sections or more without next steps had none: nothing more is asked
        let whole = "## Purpose\n- Test the mic\n## Audio setup\n- Headphones on\n## Outcome\n- It works";
        let mut e = Fake::new(|_: &[Message]| whole.to_string());
        let md = write_up(&mut e, &short(), "", true).unwrap();
        assert!(md.contains("## Outcome"));
        assert!(e.seen.iter().all(|c| !c.last().unwrap().content.starts_with("Now write only")));
    }

    #[test]
    fn next_steps_are_only_for_someone() {
        let lines = [
            said("You", 0, "Interviews from January 5. Can Marcus write the brief?"),
            said("Riley Chen", 5_000, "I'll send the deck."),
        ];
        let notes = "## Hiring\n- Two roles";
        let steps = |steps: &str| steps_for_someone(&format!("{notes}\n## Next steps\n{steps}"), &lines);
        let kept = "- **You:** post the ads\n- **Riley:** send the deck\n- **Riley Chen:** call\n- **Marcus:** write \
                    the brief\n- **The designer:** draw it\n- **Speaker 2:** test\n- **You and Riley:** meet";
        assert_eq!(steps(kept), format!("{notes}\n## Next steps\n{kept}"));
        assert_eq!(
            steps("- **Offers:** by the end of January\n  - two of them\n- **You:** post the ads\n  - on two sites"),
            format!("{notes}\n## Next steps\n- **You:** post the ads\n  - on two sites")
        );
        assert_eq!(steps("- **Offers:** by the end of January"), notes, "no heading with nothing under it");
        for closing in [
            "- **You:** Let me know if anything comes up.",
            "- **You:** Let Jay know if anything comes up, for Yourself.",
            "- **You:** Check if anything comes up later",
            "- **Riley:** talk soon",
            "- **You:** Wait for further updates.",
        ] {
            assert_eq!(steps(closing), notes, "{closing}");
        }
        assert_eq!(steps("- **Riley:** send the deck"), format!("{notes}\n## Next steps\n- **Riley:** send the deck"));
        assert_eq!(steps_for_someone(notes, &lines), notes);
    }

    #[test]
    fn next_steps_are_told_apart_by_who_does_them() {
        let steps = next_steps(
            "## Price\n- **Up:** a bit\n## Next steps\n- **You:** send the **deck**.\n- **Ana Ruiz:** new photos",
        );
        let step = |who: &str, what: &str| (who.to_string(), what.to_string());
        assert_eq!(steps, [step("You", "Send the deck"), step("Ana Ruiz", "New photos")]);
        assert_eq!(next_steps("## দাম\n- কম\n## পরবর্তী পদক্ষেপ\n- **আপনি:** কাল পাঠাবেন"), [step("আপনি", "কাল পাঠাবেন")]);
        assert_eq!(next_steps("## Price\n- **You:** want it lower"), []);
    }

    #[test]
    fn next_steps_in_another_language_stay_as_written() {
        let lines = [said("You", 0, "আমি কাল পাঠাব।")];
        for notes in [
            "## দাম\n- কম\n## পরবর্তী পদক্ষেপ\n- **আপনি:** কাল পাঠাবেন",
            "## দাম\n- কম\n## Next steps\n- **আপনি:** কাল পাঠাবেন",
            "## Precios\n- a\n## Próximos pasos\n- **Diseñador:** b",
        ] {
            assert_eq!(steps_for_someone(notes, &lines), notes);
        }
    }

    #[test]
    fn summarises_each_piece_of_a_long_meeting_then_writes_from_the_summaries_covering_start_and_end() {
        let lines: Vec<Said> = (0..400)
            .map(|i| {
                said(
                    if i % 2 == 1 { "You" } else { "Speaker 2" },
                    i * 1_000,
                    &format!("topic{i} {}", "blah ".repeat(20)),
                )
            })
            .collect();
        let topics = Regex::new(r"topic\d+").unwrap();
        let mut e = Fake::new(|m: &[Message]| {
            let p = &m[0].content;
            if m.len() > 1 {
                "NONE".into()
            } else if p.starts_with("Here is part") {
                format!("- {}", topics.find_iter(p).map(|t| t.as_str()).collect::<Vec<_>>().join(" "))
            } else {
                "## Done\n- **You:** x".into()
            }
        });
        e.context = 8_192;
        let md = write_up(&mut e, &meeting(lines), "", true).unwrap();
        let parts = e.seen.iter().filter(|c| c[0].content.starts_with("Here is part")).count();
        assert!(parts >= 2);
        let last = &e.seen[parts][0].content;
        assert!(last.contains("topic0 ") && last.contains("topic399"));
        assert!(last.starts_with("You will write the notes for a meeting that just ended. It was long"));
        assert_eq!(md, "## Done\n- **You:** x");
    }

    #[test]
    fn a_meeting_where_nothing_was_said_is_not_sent_to_the_model() {
        let mut e = Fake::new(|_: &[Message]| String::new());
        assert!(
            matches!(summarize(&mut e, &meeting(vec![]), None), Err(Error::NothingSaid(p)) if p == Path::new("m.md"))
        );
        assert!(e.seen.is_empty());
    }
}
