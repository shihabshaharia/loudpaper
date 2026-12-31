// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The real model: llama.cpp's llama-server run as a child process on 127.0.0.1, spoken to over its
//! OpenAI-compatible HTTP API with plain HTTP/1.1. It is stopped when this is dropped.

use std::fs::File;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Error;
use crate::engine::{Engine, Message, Role, Sampling, clean_answer, sampling_for};

/// Homebrew's llama-server, the one this was built against.
pub const LLAMA_SERVER: &str = "/opt/homebrew/bin/llama-server";

/// The copy inside the app, with its libraries, put there by `scripts/bundle-llama.sh`; Homebrew's without one.
/// `LOUDPAPER_LLAMA_SERVER` names another, for checking one.
pub fn llama_server() -> PathBuf {
    if let Some(chosen) = std::env::var_os("LOUDPAPER_LLAMA_SERVER") {
        return chosen.into();
    }
    let bundled = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.parent()?.join("Helpers/llama/llama-server")))
        .filter(|path| path.is_file());
    bundled.unwrap_or_else(|| LLAMA_SERVER.into())
}
/// Context to load with: room for an hour-long meeting and its notes, in about 1 GB of memory on top of the model.
pub const CONTEXT: usize = 16_384;

#[derive(Clone, Debug)]
pub struct Options {
    pub binary: PathBuf,
    pub context: usize,
    /// The same seed gives the same answer to the same prompt.
    pub seed: Option<u64>,
    /// Where the server's own lines go; nowhere when None.
    pub log: Option<PathBuf>,
    /// How long loading the model may take.
    pub load_timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self { binary: llama_server(), context: CONTEXT, seed: None, log: None, load_timeout: Duration::from_secs(180) }
    }
}

/// How long answers took, as the server measured them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timings {
    pub calls: u64,
    pub read_tokens: u64,
    pub read_ms: f64,
    pub written_tokens: u64,
    pub written_ms: f64,
}

pub struct Server {
    child: Child,
    port: u16,
    context: usize,
    sampling: Sampling,
    seed: Option<u64>,
    /// The answers' timings, added up since this was last reset.
    pub timings: Timings,
}

impl Server {
    /// Starts llama-server on `model` and waits until it has loaded it.
    pub fn start(model: &Path, o: Options) -> Result<Self, Error> {
        if !model.is_file() {
            return Err(Error::Engine(format!("no model at {}", model.display())));
        }
        let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(engine)?.port();
        let out = match &o.log {
            Some(log) => Stdio::from(File::create(log).map_err(|e| Error::Read(log.clone(), e))?),
            None => Stdio::null(),
        };
        let err = match &o.log {
            Some(log) => Stdio::from(File::options().append(true).open(log).map_err(|e| Error::Read(log.clone(), e))?),
            None => Stdio::null(),
        };
        // started by a small shell that stops it when this process is gone, even if it was force-quit or killed and
        // never got to drop the server: a model left running holds gigabytes
        let child = Command::new("/bin/sh")
            .args(["-c", WATCHER, "sh", &std::process::id().to_string()])
            .arg(&o.binary)
            .arg("--model")
            .arg(model)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["--ctx-size", &o.context.to_string(), "--parallel", "1"])
            // Yogurt asks Gemma for no thinking: its thoughts would eat the answer's tokens
            .args(["--reasoning", "off", "--no-webui"])
            // no copies of earlier prompts kept in memory (up to 8 GB by default), and nothing of them shown to others
            .args(["--cache-ram", "0", "--no-slots"])
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err)
            .spawn()
            .map_err(|e| Error::Engine(format!("{}: {e}", o.binary.display())))?;
        let sampling = sampling_for(arch(model).as_deref());
        let mut server = Self { child, port, context: o.context, sampling, seed: o.seed, timings: Timings::default() };
        server.wait(o.load_timeout)?;
        Ok(server)
    }

    /// The server's process, to measure its memory: the one its watching shell started.
    pub fn pid(&self) -> u32 {
        let found = Command::new("pgrep").args(["-P", &self.child.id().to_string(), "-f", "llama-server"]).output();
        found.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()).unwrap_or(self.child.id())
    }

    fn wait(&mut self, timeout: Duration) -> Result<(), Error> {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().map_err(engine)? {
                return Err(Error::Engine(format!("llama-server stopped while loading ({status})")));
            }
            if let Ok((200, _)) = request(self.port, "GET", "/health", None, Duration::from_secs(2)) {
                return Ok(());
            }
            if start.elapsed() > timeout {
                return Err(Error::Engine("llama-server took too long to load the model".into()));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn post(&self, path: &str, body: &Value) -> Result<Value, Error> {
        let (status, text) = request(self.port, "POST", path, Some(&body.to_string()), Duration::from_secs(600))?;
        if status != 200 {
            // its own message, not the whole answer: that may quote what it was sent, the meeting's words, into the log
            let said = serde_json::from_str::<Value>(&text).ok().and_then(|answer| {
                answer.pointer("/error/message").and_then(Value::as_str).map(|said| said.chars().take(200).collect())
            });
            return Err(Error::Engine(format!(
                "llama-server answered {status}: {}",
                said.unwrap_or_else(|| "no message".to_string())
            )));
        }
        serde_json::from_str(&text).map_err(|e| Error::Engine(format!("llama-server's answer: {e}")))
    }

    fn answer(&mut self, messages: &[Message], max_tokens: usize, s: Sampling) -> Result<String, Error> {
        let role = |r: Role| match r {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        let mut body = json!({
            "messages": messages.iter().map(|m| json!({"role": role(m.role), "content": m.content})).collect::<Vec<_>>(),
            "max_tokens": max_tokens,
            "temperature": s.temperature,
            "top_p": s.top_p,
            "top_k": s.top_k,
            "min_p": s.min_p,
            "repeat_last_n": s.repeat_last_n,
            "repeat_penalty": s.repeat_penalty,
            "presence_penalty": s.presence_penalty,
            "cache_prompt": true,
            "stream": false,
        });
        if let Some(seed) = self.seed {
            body["seed"] = json!(seed);
        }
        let answer = self.post("/v1/chat/completions", &body)?;
        let t = &answer["timings"];
        let sum = &mut self.timings;
        sum.calls += 1;
        sum.read_tokens += t["prompt_n"].as_u64().unwrap_or(0);
        sum.read_ms += t["prompt_ms"].as_f64().unwrap_or(0.0);
        sum.written_tokens += t["predicted_n"].as_u64().unwrap_or(0);
        sum.written_ms += t["predicted_ms"].as_f64().unwrap_or(0.0);
        let text = answer["choices"][0]["message"]["content"].as_str().unwrap_or_default();
        Ok(clean_answer(text))
    }
}

/// The temperature of [`Engine::chat_steady`]. At Gemma's own 1.0, summaries often gave a task to the wrong person.
const STEADY: f32 = 0.2;

impl Engine for Server {
    fn chat(&mut self, messages: &[Message], max_tokens: usize) -> Result<String, Error> {
        self.answer(messages, max_tokens, self.sampling)
    }

    fn chat_steady(&mut self, messages: &[Message], max_tokens: usize) -> Result<String, Error> {
        self.answer(messages, max_tokens, Sampling { temperature: STEADY, ..self.sampling })
    }

    fn context_size(&self) -> usize {
        self.context
    }

    fn count(&mut self, text: &str) -> usize {
        let tokens = self.post("/tokenize", &json!({"content": text}));
        tokens.ok().and_then(|t| t["tokens"].as_array().map(Vec::len)).unwrap_or_else(|| crate::engine::guess(text))
    }
}

/// Runs the server (`$2…`) and waits while it and the app (`$1`) are both running; stops it when the app is gone or
/// when told to stop. Asked first, then made to: once it never heard, and everything that needs the model waited on it.
const WATCHER: &str = r#"parent=$1; shift
"$@" &
server=$!
stop() {
  kill $server 2>/dev/null
  tries=0
  while [ $tries -lt 25 ] && kill -0 $server 2>/dev/null; do sleep 0.2; tries=$((tries + 1)); done
  kill -9 $server 2>/dev/null
  wait $server 2>/dev/null
}
trap 'stop; exit 0' TERM INT HUP
while kill -0 "$parent" 2>/dev/null && kill -0 $server 2>/dev/null; do sleep 1; done
stop"#;

impl Drop for Server {
    fn drop(&mut self) {
        // asked, not killed: the shell then stops the server before it goes
        let stopped = Command::new("kill").arg(self.child.id().to_string()).status().is_ok_and(|s| s.success());
        if !stopped {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

fn engine(e: std::io::Error) -> Error {
    Error::Engine(e.to_string())
}

/// One HTTP/1.1 request to the server, its status and body.
fn request(port: u16, method: &str, path: &str, body: Option<&str>, timeout: Duration) -> Result<(u16, String), Error> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(engine)?;
    stream.set_read_timeout(Some(timeout)).map_err(engine)?;
    let body = body.unwrap_or_default();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(body.as_bytes())).map_err(engine)?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(engine)?;
    parse_response(&raw).ok_or_else(|| Error::Engine("llama-server sent an answer that isn't HTTP".into()))
}

fn parse_response(raw: &[u8]) -> Option<(u16, String)> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..split]).ok()?;
    let status = head.split(' ').nth(1)?.parse().ok()?;
    let chunked = head.lines().any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("transfer-encoding:") && l.contains("chunked")
    });
    let mut body = &raw[split + 4..];
    if !chunked {
        return Some((status, String::from_utf8_lossy(body).into_owned()));
    }
    let mut out = Vec::new();
    loop {
        let end = body.windows(2).position(|w| w == b"\r\n")?;
        let size = std::str::from_utf8(&body[..end]).ok()?.split(';').next()?.trim();
        let size = usize::from_str_radix(size, 16).ok()?;
        if size == 0 {
            break;
        }
        out.extend_from_slice(body.get(end + 2..end + 2 + size)?);
        body = body.get(end + 4 + size..)?;
    }
    Some((status, String::from_utf8_lossy(&out).into_owned()))
}

/// The model file's architecture (general.architecture), read from the GGUF header, for its sampling.
pub fn arch(model: &Path) -> Option<String> {
    let mut head = vec![0u8; 1 << 16];
    let n = File::open(model).ok()?.read(&mut head).ok()?;
    let head = &head[..n];
    if head.get(..4)? != b"GGUF" {
        return None;
    }
    let u64_at = |i: usize| Some(u64::from_le_bytes(head.get(i..i + 8)?.try_into().ok()?) as usize);
    let u32_at = |i: usize| Some(u32::from_le_bytes(head.get(i..i + 4)?.try_into().ok()?));
    let mut at = 24;
    // the first few keys; general.architecture comes first in practice
    for _ in 0..u64_at(16)?.min(8) {
        let key_len = u64_at(at)?;
        let key = head.get(at + 8..at + 8 + key_len)?;
        at += 8 + key_len;
        // only string values (type 8) are walked past; the architecture is one
        if u32_at(at)? != 8 {
            return None;
        }
        let len = u64_at(at + 4)?;
        let value = head.get(at + 12..at + 12 + len)?;
        if key == b"general.architecture" {
            return String::from_utf8(value.to_vec()).ok();
        }
        at += 12 + len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_plain_and_chunked_answers() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(parse_response(plain), Some((200, "{}".into())));
        let chunked = b"HTTP/1.1 503 Busy\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\n\r\n";
        assert_eq!(parse_response(chunked), Some((503, "{\"a\":1}".into())));
        assert_eq!(parse_response(b"nonsense"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_server_that_wont_stop_is_made_to() {
        // how long one takes to be gone once its watcher is told to stop
        let stopping = |server: &str| {
            let me = std::process::id().to_string();
            let mut watcher =
                Command::new("/bin/sh").args(["-c", WATCHER, "sh", &me, "/bin/sh", "-c", server]).spawn().unwrap();
            std::thread::sleep(Duration::from_millis(500));
            let children =
                Command::new("pgrep").args(["-P", &watcher.id().to_string(), "-f", "while"]).output().unwrap();
            let child = String::from_utf8_lossy(&children.stdout).trim().to_string();
            assert!(child.parse::<u32>().is_ok(), "the server is running: {child:?}");
            let asked = Instant::now();
            assert!(Command::new("kill").arg(watcher.id().to_string()).status().unwrap().success());
            watcher.wait().unwrap();
            let gone = !Command::new("kill").args(["-0", &child]).stderr(Stdio::null()).status().unwrap().success();
            assert!(gone, "nothing is left running");
            asked.elapsed()
        };
        assert!(stopping("while :; do sleep 0.1; done") < Duration::from_secs(4), "one that does is only asked");
        assert!(stopping("trap '' TERM; while :; do sleep 0.1; done") < Duration::from_secs(15));
    }

    #[test]
    fn no_model_file_is_an_error_not_a_hang() {
        let e = Server::start(Path::new("/nonexistent.gguf"), Options::default()).err();
        assert!(matches!(e, Some(Error::Engine(_))));
    }
}
