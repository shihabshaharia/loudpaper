// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Gemini, Google's model, with the person's own key: the same questions as the model on this computer, but what's
//! asked goes to Google. Only used once they've chosen it.

use std::fmt;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

use crate::Error;
use crate::engine::{Engine, Message, Role, clean_answer};
use crate::library::prompt::ABOUT_ASK;

/// Small, cheap and hardly thinks before it writes.
pub const MODEL: &str = "gemini-3.5-flash-lite";
/// The one that comes with the system, here and on Windows.
const CURL: &str = if cfg!(windows) { r"C:\Windows\System32\curl.exe" } else { "/usr/bin/curl" };
/// Google's address for programs written for OpenAI's.
const ADDRESS: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
/// Far less than it can read, which is a million: so one question can't cost much. A long day's meetings fit.
const CONTEXT: usize = 200_000;
/// What it thinks counts as written, and can't be turned off: room for that on top of the answer's.
const THINKING: usize = 8_192;
const LONGEST: Duration = Duration::from_secs(180);
/// Before the one other try, when Google is busy.
const BUSY: Duration = Duration::from_secs(3);
/// Before the one other try, when the key asked too often: its limit is counted by the minute.
const TOO_FAST: Duration = Duration::from_secs(62);

/// Their key. Never written out: not in a log, an error or a list of what's running.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    /// From what was pasted; None if it can't be a key.
    pub fn new(pasted: &str) -> Option<Self> {
        let key = pasted.trim();
        // a quote, a backslash or a new line would be read as more of curl's instructions
        let plain = key.chars().all(|c| c.is_ascii_graphic() && c != '"' && c != '\\');
        (plain && (20..=300).contains(&key.len())).then(|| Self(key.to_string()))
    }

    /// Its last four letters, to tell it from another.
    pub fn tail(&self) -> &str {
        &self.0[self.0.len() - 4..]
    }

    /// The key itself, to be kept.
    pub fn secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Key(…)")
    }
}

#[derive(Debug)]
pub struct Gemini {
    key: Key,
    model: String,
    address: String,
    patient: bool,
    longest: Duration,
    once: bool,
}

impl Gemini {
    /// `model` for another than [`MODEL`].
    pub fn new(key: Key, model: Option<String>) -> Self {
        Self {
            key,
            model: model.unwrap_or_else(|| MODEL.into()),
            address: ADDRESS.into(),
            patient: false,
            longest: LONGEST,
            once: false,
        }
    }

    /// One that asks another address, to try it without Google.
    pub fn at(self, address: String) -> Self {
        Self { address, ..self }
    }

    /// Whether to wait a minute and try again when the key asks too fast: not while a person waits for the answer.
    pub fn patient(self, patient: bool) -> Self {
        Self { patient, ..self }
    }

    /// One that gives up after this long and never tries again: for what's only worth having at once.
    pub fn within(self, longest: Duration) -> Self {
        Self { longest, once: true, ..self }
    }

    /// Whether the key works, by a question of a few words: a list of models would come for some that can't ask.
    pub fn check(&mut self) -> Result<(), Error> {
        self.chat(&[Message::user("Answer with the word OK.")], 16).map(drop)
    }

    /// What curl is told, on its standard input: on its command line, any program could read the key and the meeting.
    fn instructions(&self, body: &str) -> String {
        // only https, unless it's another address, to try it
        let proto = if self.address == ADDRESS { "=https" } else { "=http,https" };
        format!(
            "url = \"{}/chat/completions\"\nproto = \"{proto}\"\nmax-time = {}\nsilent\n\
             header = \"Authorization: Bearer {}\"\nheader = \"Content-Type: application/json\"\n\
             write-out = \"\\n%{{http_code}}\"\ndata-raw = \"{}\"\n",
            self.address,
            self.longest.as_secs_f32(),
            self.key.0,
            // JSON has its line ends written as \n already
            body.replace('\\', "\\\\").replace('"', "\\\""),
        )
    }

    fn ask(&self, body: &str) -> Result<String, Refusal> {
        // --disable, first: nothing from their own .curlrc. Never on to another address: the key would go with it
        let mut curl = Command::new(CURL)
            .args(["--disable", "--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| Refusal::other(format!("curl: {error}")))?;
        if let Some(mut stdin) = curl.stdin.take() {
            // if it stopped early, how it ended says more
            let _ = stdin.write_all(self.instructions(body).as_bytes());
        }
        let out = curl.wait_with_output().map_err(|error| Refusal::other(format!("curl: {error}")))?;
        match out.status.code() {
            Some(0) => {}
            Some(28) => return Err(Refusal::other("Google took too long to answer. Try again")),
            _ => return Err(Refusal::other("Google couldn’t be reached. Check that this Mac is online")),
        }
        let said = String::from_utf8_lossy(&out.stdout);
        let (body, status) = said.rsplit_once('\n').unwrap_or(("", &said));
        read(status.trim().parse().unwrap_or(0), body)
            .map_err(|r| Refusal { why: r.why.replace(&self.key.0, "…"), ..r })
    }
}

/// Why there's no answer.
#[derive(Debug, PartialEq, Eq)]
struct Refusal {
    why: String,
    again: Again,
}

/// Whether it may well answer if asked again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Again {
    No,
    Soon,
    InAMinute,
}

impl Refusal {
    fn other(why: impl Into<String>) -> Self {
        Self { why: why.into(), again: Again::No }
    }
}

/// The answer in what Google sent back, or why there's none, in words for the person.
fn read(status: u16, body: &str) -> Result<String, Refusal> {
    let sent: Value = serde_json::from_str(body).unwrap_or_default();
    if status == 200 {
        let choice = &sent["choices"][0];
        let text = clean_answer(choice["message"]["content"].as_str().unwrap_or_default());
        return match choice["finish_reason"].as_str() {
            _ if !text.is_empty() => Ok(text),
            Some("length") => Err(Refusal::other("Gemini ran out of room before it wrote anything. Try again")),
            Some("content_filter") => Err(Refusal::other("Gemini wouldn’t write about this one")),
            _ => Err(Refusal::other("Gemini sent an empty answer. Try again")),
        };
    }
    // sometimes in a list
    let error = sent.get("error").or_else(|| sent.get(0)?.get("error")).cloned().unwrap_or_default();
    let said = error["message"].as_str().unwrap_or_default();
    let says = |words: &[&str]| {
        let all = error.to_string().to_lowercase();
        words.iter().any(|word| all.contains(word))
    };
    let today = says(&["perday", "per day", "daily", "quota_exceeded"]);
    let again = match status {
        429 if !today => Again::InAMinute,
        500.. => Again::Soon,
        _ => Again::No,
    };
    let why = match status {
        401 => BAD_KEY.into(),
        400 if says(&["api key not valid", "api_key_invalid", "api key expired"]) => BAD_KEY.into(),
        402 => "The Gemini account is out of credit. Add some in Google AI Studio".into(),
        403 => "Google doesn’t let this key use Gemini. Check it in Google AI Studio".into(),
        404 => "This Gemini model isn’t there any more. Look for a new version of Loudpaper".into(),
        429 if today => "This key’s Gemini limit is used up for today. Try again tomorrow, or use a paid key".into(),
        429 => "Gemini’s limit for this key is reached. Try again in a minute".into(),
        500..=599 => "Gemini is too busy right now. Try again in a few minutes".into(),
        _ if said.is_empty() => format!("Google answered with error {status}"),
        _ => format!("Google said: {}", said.chars().take(200).collect::<String>()),
    };
    Err(Refusal { why, again })
}

const BAD_KEY: &str = "Google didn’t accept this key. A new key can take a minute to work";

impl Engine for Gemini {
    fn chat(&mut self, messages: &[Message], max_tokens: usize) -> Result<String, Error> {
        let messages: Vec<Value> = messages
            .iter()
            .map(|m| {
                let role = match m.role {
                    Role::System => "system",
                    Role::User => "user",
                    Role::Assistant => "assistant",
                };
                json!({"role": role, "content": m.content.replace(ABOUT_ASK, &about_ask())})
            })
            .collect();
        // nothing about chance or repeats: these models leave it out, and later ones may refuse it
        let body = json!({"model": self.model, "messages": messages, "max_tokens": max_tokens + THINKING}).to_string();
        let answer = match self.ask(&body) {
            Err(Refusal { again: Again::Soon, .. }) if !self.once => {
                std::thread::sleep(BUSY);
                self.ask(&body)
            }
            Err(Refusal { again: Again::InAMinute, .. }) if self.patient && !self.once => {
                std::thread::sleep(TOO_FAST);
                self.ask(&body)
            }
            answer => answer,
        };
        answer.map_err(|refusal| Error::Service(refusal.why))
    }

    // `count` stays the guess: asking Google to count would send the meeting once more
    fn context_size(&self) -> usize {
        CONTEXT
    }
}

/// Who Ask is, when it's Gemini: it isn't on this computer.
fn about_ask() -> String {
    ABOUT_ASK.replace(
        "a private dictation and meeting notes app that runs entirely on this computer.",
        "a dictation and meeting notes app. The meetings are kept on this computer; to answer, parts of them are sent \
         to Google's Gemini with the person's own key.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;

    const KEY: &str = "made-up-key-0123456789-abcd";

    #[test]
    fn a_key_is_one_plain_word_and_never_shows() {
        let key = Key::new(&format!("  {KEY}\n")).unwrap();
        assert_eq!(key.tail(), "abcd");
        assert!(!format!("{:?}", Gemini::new(key, None)).contains("0123"));
        for bad in ["", "short", "two words in it, not a key", "a\"quote-in-it-0123456789", "line\nurl=evil-0123456789"]
        {
            assert_eq!(Key::new(bad), None, "{bad}");
        }
    }

    #[test]
    fn what_google_sends_is_the_answer_or_plain_words_why_not() {
        let answer = r###"{"choices":[{"finish_reason":"stop","message":{"content":"## Budget\n- Agreed"}}]}"###;
        assert_eq!(read(200, answer).unwrap(), "## Budget\n- Agreed");
        // all its room went on thinking
        let cut = r#"{"choices":[{"finish_reason":"length","message":{"role":"assistant"}}]}"#;
        assert!(read(200, cut).unwrap_err().why.contains("ran out of room"));
        let why = |status, body| read(status, body).unwrap_err().why;
        assert_eq!(why(401, ""), BAD_KEY);
        assert_eq!(why(400, r#"[{"error":{"code":400,"message":"API key not valid. Pass one."}}]"#), BAD_KEY);
        assert!(why(429, r#"{"error":{"code":"quota_exceeded","message":"x"}}"#).contains("for today"));
        assert!(why(429, r#"{"error":{"code":"rate_limit_exceeded"}}"#).contains("in a minute"));
        let again = |status, body| read(status, body).unwrap_err().again;
        assert_eq!(again(503, "<html>"), Again::Soon);
        assert_eq!(again(429, r#"{"error":{"code":"rate_limit_exceeded"}}"#), Again::InAMinute);
        assert_eq!(again(429, r#"{"error":{"message":"GenerateRequestsPerDayPerProject"}}"#), Again::No);
        assert_eq!(again(401, ""), Again::No);
        assert_eq!(why(400, r#"{"error":{"message":"No such field"}}"#), "Google said: No such field");
        assert_eq!(why(0, ""), "Google answered with error 0");
    }

    /// Answers one request on this computer, and hands over what was asked.
    fn stand_in(status: &'static str, body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (mut all, mut some) = (Vec::new(), [0; 65536]);
            loop {
                let text = String::from_utf8_lossy(&all).into_owned();
                if let Some((head, sent)) = text.split_once("\r\n\r\n") {
                    let long = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")?.parse::<usize>().ok());
                    if sent.len() >= long.unwrap_or(0) {
                        break;
                    }
                    if head.contains("100-continue") && sent.is_empty() {
                        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
                    }
                }
                let n = stream.read(&mut some).unwrap();
                all.extend_from_slice(&some[..n]);
            }
            let long = body.len();
            write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {long}\r\nConnection: close\r\n\r\n{body}").unwrap();
            String::from_utf8(all).unwrap()
        });
        (address, asked)
    }

    #[test]
    fn a_meeting_goes_over_as_it_is() {
        let (address, asked) =
            stand_in("200 OK", r#"{"choices":[{"finish_reason":"stop","message":{"content":"Fine."}}]}"#);
        let mut gemini = Gemini::new(Key::new(KEY).unwrap(), None).at(address);
        // quotes, backslashes, lines, other letters, and long
        let said = format!("{ABOUT_ASK}\n\"C:\\new\"\tকাল দেখা হবে\n@file {}", "Kim: it's 5% off.\n".repeat(20_000));
        assert_eq!(gemini.chat(&[Message::user(said.clone())], 100).unwrap(), "Fine.");
        let asked = asked.join().unwrap();
        let (head, body) = asked.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("POST /chat/completions"), "{head}");
        assert!(head.contains(&format!("Authorization: Bearer {KEY}")));
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["model"], MODEL);
        assert_eq!(body["max_tokens"], 100 + THINKING);
        let content = body["messages"][0]["content"].as_str().unwrap();
        assert_eq!(content, said.replace(ABOUT_ASK, &about_ask()));
        assert!(content.contains("sent to Google") && !content.contains("entirely on this computer"));
    }

    #[test]
    fn in_a_hurry_it_gives_up_and_doesnt_try_again() {
        let hurried =
            |address| Gemini::new(Key::new(KEY).unwrap(), None).at(address).within(Duration::from_millis(400));
        let began = std::time::Instant::now();
        let (address, asked) = stand_in("503 Busy", "{}");
        assert!(hurried(address).chat(&[Message::user("hi")], 10).is_err());
        asked.join().unwrap();
        // one that never answers
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", silent.local_addr().unwrap());
        assert!(hurried(address).chat(&[Message::user("hi")], 10).is_err());
        assert!(began.elapsed() < BUSY, "{:?}", began.elapsed());
    }

    #[test]
    fn a_refusal_is_told_without_the_key() {
        let (address, asked) =
            stand_in("400 Bad Request", r#"{"error":{"message":"Bad: made-up-key-0123456789-abcd"}}"#);
        let error = Gemini::new(Key::new(KEY).unwrap(), None).at(address).check().unwrap_err();
        assert_eq!(error.to_string(), "Google said: Bad: …");
        asked.join().unwrap();
        // nobody there
        let nobody = Gemini::new(Key::new(KEY).unwrap(), None).at("http://127.0.0.1:1".into()).check().unwrap_err();
        assert!(nobody.to_string().contains("online"), "{nobody}");
    }
}
