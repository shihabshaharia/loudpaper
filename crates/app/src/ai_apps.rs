// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Connecting AI apps to the meetings, so they can read them: each is told how to start `loudpaper-mcp`, the server that
//! lets them. One click does it: Claude Code's and Codex's own `mcp add` is run, and the others' settings files are added
//! to. Any app not listed here can be given [`setup`], to paste into its own settings. Whether the server answers is up to Loudpaper's own setting,
//! which connecting turns on.
//!
//! Connecting and disconnecting wait on files and other programs: call them off the window's thread. Whether an app is
//! connected is read from its settings files, quickly.

use crate::look::Logo;
use serde_json::{Value, json};
use std::{
    fs, io,
    ops::Range,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

/// What Loudpaper is called in each app's list of servers.
const NAME: &str = "loudpaper";
/// The name before: taken out when the app is connected again, as that server is gone.
const NAME_BEFORE: &str = "sayvis";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
    /// The Claude app: its chats read one list, its Code tab another, and both are added to.
    Claude,
    ClaudeCode,
    Codex,
    Cursor,
    VsCode,
    OpenCode,
    Gemini,
}

/// How a settings file lists its servers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// `mcpServers`, as most have it.
    Usual,
    /// `servers`, in VS Code's file.
    VsCode,
    /// `mcp`, in OpenCode 1, and `mcp.servers`, in OpenCode 2.
    OpenCode1,
    OpenCode2,
}

impl Shape {
    /// The names to go down by, to the list.
    fn list(self) -> &'static [&'static str] {
        match self {
            Self::Usual => &["mcpServers"],
            Self::VsCode => &["servers"],
            Self::OpenCode1 => &["mcp"],
            Self::OpenCode2 => &["mcp", "servers"],
        }
    }

    /// What starts `server`.
    fn entry(self, server: &Path) -> Value {
        let server = server.to_string_lossy();
        match self {
            Self::Usual => json!({"command": server}),
            Self::VsCode => json!({"type": "stdio", "command": server}),
            Self::OpenCode1 => json!({"type": "local", "command": [server], "enabled": true}),
            Self::OpenCode2 => json!({"type": "local", "command": [server]}),
        }
    }
}

impl App {
    /// None for one whose logo Loudpaper doesn't have.
    pub fn logo(self) -> Option<Logo> {
        match self {
            Self::Claude => Some(Logo::Claude),
            Self::ClaudeCode => Some(Logo::ClaudeCode),
            Self::Codex => Some(Logo::Codex),
            Self::Cursor => Some(Logo::Cursor),
            Self::VsCode | Self::OpenCode | Self::Gemini => None,
        }
    }
}

pub const APPS: [App; 7] =
    [App::Claude, App::ClaudeCode, App::Codex, App::Cursor, App::VsCode, App::OpenCode, App::Gemini];

impl App {
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::VsCode => "VS Code",
            Self::OpenCode => "OpenCode",
            Self::Gemini => "Gemini CLI",
        }
    }

    /// What it is, for someone who may not know.
    pub fn about(self) -> &'static str {
        match self {
            Self::Claude => "The Claude app, for chats and its Code tab",
            Self::ClaudeCode => "Claude in the terminal",
            Self::Codex => "OpenAI’s Codex app and command line",
            Self::Cursor => "The code editor",
            Self::VsCode => "The code editor, for Copilot’s agent",
            Self::OpenCode => "The open-source coding agent",
            Self::Gemini => "Google’s Gemini in the terminal",
        }
    }

    /// A link that opens it with `prompt` written in, ready to send. None for one that has no such links.
    pub fn ask(self, prompt: &str) -> Option<String> {
        let prompt = escaped(prompt);
        match self {
            Self::Claude => Some(format!("claude://claude.ai/new?q={prompt}")),
            Self::ClaudeCode => Some(format!("claude://code/new?q={prompt}")),
            Self::Codex => Some(format!("codex://new?prompt={prompt}")),
            Self::Cursor => Some(format!("cursor://anysphere.cursor-deeplink/prompt?text={prompt}")),
            Self::VsCode | Self::OpenCode | Self::Gemini => None,
        }
    }

    pub fn can_be_asked(self) -> bool {
        self.ask("").is_some()
    }
}

/// What's asked about one meeting, naming Loudpaper so the AI app doesn't look for it elsewhere.
pub fn prompt(title: &str, link: &str) -> String {
    format!(
        "Read my Loudpaper meeting “{title}” ({link}) with the Loudpaper tools, then tell me the main points and what I \
         need to do next."
    )
}

/// Their own question, saying where the notes are, so the AI app doesn't look for them elsewhere.
pub fn question(asked: &str) -> String {
    let asked = asked.trim();
    format!("{asked}\n\nMy meeting notes are in Loudpaper: read them with the Loudpaper tools.")
}

/// What's asked about one to-do, and the title and link of the meeting it's from.
pub fn to_do_prompt(what: &str, from: Option<(&str, &str)>) -> String {
    let from = from.map(|(title, link)| {
        format!(" It’s from my meeting “{title}” ({link}): read that first with the Loudpaper tools.")
    });
    format!(
        "Help me with this, from my action items in Loudpaper: “{what}”.{} Once it’s really done, tick it off with \
         Loudpaper’s finish_to_do.",
        from.unwrap_or_default()
    )
}

/// What to paste into the settings of an app that isn't listed here.
pub fn setup(server: &Path) -> String {
    in_shape(Shape::Usual, server)
}

fn in_shape(shape: Shape, server: &Path) -> String {
    let entry = json!({NAME: shape.entry(server)});
    let setup = shape.list().iter().rev().fold(entry, |inside, name| json!({*name: inside}));
    serde_json::to_string_pretty(&setup).unwrap_or_default()
}

/// The server, beside the app itself.
pub fn server() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("loudpaper-mcp"))
}

/// Where the AI apps keep their settings: the home folder, or `LOUDPAPER_AI_HOME`, a made-up one for checks, in which
/// nothing outside it is looked at or run.
#[derive(Clone, Debug)]
pub struct Home {
    dir: PathBuf,
    made_up: bool,
}

impl Home {
    pub fn find() -> Option<Self> {
        match std::env::var_os("LOUDPAPER_AI_HOME") {
            Some(dir) => Some(Self { dir: dir.into(), made_up: true }),
            None => Some(Self { dir: std::env::home_dir()?, made_up: false }),
        }
    }

    #[cfg(test)]
    fn made_up(dir: &Path) -> Self {
        Self { dir: dir.to_path_buf(), made_up: true }
    }

    fn claude_desktop(&self) -> PathBuf {
        // TODO(windows): %APPDATA%\Claude
        self.dir.join("Library/Application Support/Claude/claude_desktop_config.json")
    }

    fn claude_code(&self) -> PathBuf {
        self.dir.join(".claude.json")
    }

    /// Where Codex keeps which models there are for them.
    pub fn codex_models(&self) -> PathBuf {
        self.dir.join(".codex/models_cache.json")
    }

    fn codex(&self) -> PathBuf {
        self.dir.join(".codex/config.toml")
    }

    fn cursor(&self) -> PathBuf {
        self.dir.join(".cursor/mcp.json")
    }

    fn vs_code(&self) -> PathBuf {
        self.dir.join("Library/Application Support/Code/User/mcp.json")
    }

    /// The one it has: it reads either.
    fn opencode(&self) -> PathBuf {
        let folder = self.dir.join(".config/opencode");
        let commented = folder.join("opencode.jsonc");
        if commented.exists() { commented } else { folder.join("opencode.json") }
    }

    fn gemini(&self) -> PathBuf {
        self.dir.join(".gemini/settings.json")
    }

    /// The settings file of an app that's connected by adding to it, and how that lists servers.
    fn settings_of(&self, app: App) -> Option<(PathBuf, Shape)> {
        match app {
            App::Claude => Some((self.claude_desktop(), Shape::Usual)),
            App::Cursor => Some((self.cursor(), Shape::Usual)),
            App::Gemini => Some((self.gemini(), Shape::Usual)),
            App::VsCode => Some((self.vs_code(), Shape::VsCode)),
            App::OpenCode => {
                let file = self.opencode();
                let two = fs::read_to_string(&file)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .is_some_and(|settings| settings["mcp"]["servers"].is_object());
                Some((file, if two { Shape::OpenCode2 } else { Shape::OpenCode1 }))
            }
            App::ClaudeCode | App::Codex => None,
        }
    }

    fn applications(&self) -> PathBuf {
        match self.made_up {
            true => self.dir.join("Applications"),
            false => PathBuf::from("/Applications"),
        }
    }

    /// A command-line program, wherever it was put: an app opened from the Finder isn't told the terminal's PATH.
    pub fn program(&self, name: &str) -> Option<PathBuf> {
        let mut places = vec![self.dir.join(".local/bin"), self.dir.join(".opencode/bin"), self.dir.join(".bun/bin")];
        if !self.made_up {
            places.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
            places.push(self.dir.join(".claude/local"));
            places.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
        }
        if name == "codex" {
            places.push(self.applications().join("Codex.app/Contents/Resources"));
        }
        places.into_iter().map(|place| place.join(name)).find(|program| program.is_file())
    }

    /// It's on this Mac.
    pub fn has(&self, app: App) -> bool {
        match app {
            App::Claude => {
                self.applications().join("Claude.app").exists()
                    || self.claude_desktop().parent().is_some_and(Path::is_dir)
            }
            App::ClaudeCode => self.program("claude").is_some(),
            App::Codex => self.program("codex").is_some(),
            App::Cursor => self.applications().join("Cursor.app").exists() || self.dir.join(".cursor").is_dir(),
            App::VsCode => self.applications().join("Visual Studio Code.app").exists(),
            App::OpenCode => self.program("opencode").is_some() || self.opencode().exists(),
            App::Gemini => self.program("gemini").is_some() || self.gemini().exists(),
        }
    }

    /// It's been told to start this server.
    pub fn connected(&self, app: App, server: &Path) -> bool {
        match app {
            App::ClaudeCode => listed(&self.claude_code(), Shape::Usual, server),
            App::Codex => fs::read_to_string(self.codex()).is_ok_and(|text| in_codex(&text, server)),
            _ => self.settings_of(app).is_some_and(|(file, shape)| listed(&file, shape, server)),
        }
    }

    /// Tells `app` to start the server. Waits on files and on the app's own command.
    pub fn connect(&self, app: App, server: &Path) -> Result<(), String> {
        if !self.made_up && !server.to_string_lossy().contains(".app/Contents/MacOS/") {
            return Err("This copy of Loudpaper isn’t an installed one, so it isn’t added to AI apps".into());
        }
        let path = server.to_string_lossy();
        match app {
            App::Claude => {
                change(&self.claude_desktop(), Shape::Usual, Some(server))?;
                // its Code tab reads what Claude Code does: added there too when it can be
                if self.program("claude").is_some()
                    && let Err(error) = self.connect(App::ClaudeCode, server)
                {
                    eprintln!("ai apps: Claude's Code tab: {error}");
                }
                Ok(())
            }
            App::ClaudeCode => {
                for name in [NAME, NAME_BEFORE] {
                    let _ = self.run("claude", &["mcp", "remove", "--scope", "user", name]);
                }
                self.run("claude", &["mcp", "add", "--scope", "user", NAME, "--", &path])
            }
            App::Codex => {
                for name in [NAME, NAME_BEFORE] {
                    let _ = self.run("codex", &["mcp", "remove", name]);
                }
                self.run("codex", &["mcp", "add", NAME, "--", &path])
            }
            App::OpenCode => {
                let (file, mut shape) = self.settings_of(app).ok_or("Its settings weren’t found")?;
                // with no servers yet, the file doesn't say which OpenCode it's for
                if shape == Shape::OpenCode1 && self.opencode_is_new() {
                    shape = Shape::OpenCode2;
                }
                change(&file, shape, Some(server))
            }
            App::Cursor | App::VsCode | App::Gemini => {
                let (file, shape) = self.settings_of(app).ok_or("Its settings weren’t found")?;
                change(&file, shape, Some(server))
            }
        }
    }

    pub fn disconnect(&self, app: App) -> Result<(), String> {
        match app {
            App::Claude => {
                change(&self.claude_desktop(), Shape::Usual, None)?;
                match self.program("claude") {
                    Some(_) => self.disconnect(App::ClaudeCode),
                    None => Ok(()),
                }
            }
            App::ClaudeCode => self.run("claude", &["mcp", "remove", "--scope", "user", NAME]),
            App::Codex => self.run("codex", &["mcp", "remove", NAME]),
            App::Cursor | App::VsCode | App::OpenCode | App::Gemini => {
                let (file, shape) = self.settings_of(app).ok_or("Its settings weren’t found")?;
                change(&file, shape, None)
            }
        }
    }

    /// What to add to its settings by hand, when that couldn't be done for them.
    pub fn by_hand(&self, app: App, server: &Path) -> Option<String> {
        self.settings_of(app).map(|(_, shape)| in_shape(shape, server))
    }

    /// OpenCode 2 or newer, which lists servers elsewhere than OpenCode 1 does.
    fn opencode_is_new(&self) -> bool {
        let Some(program) = self.program("opencode") else { return false };
        let said = Command::new(program).arg("--version").output().map(|out| out.stdout).unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
        let major = said.trim().trim_start_matches('v').split('.').next().and_then(|n| n.parse::<u32>().ok());
        major.is_some_and(|major| major >= 2)
    }

    fn run(&self, name: &str, args: &[&str]) -> Result<(), String> {
        let program = self.program(name).ok_or_else(|| format!("{name} isn’t on this Mac"))?;
        let mut command = Command::new(program);
        command.args(args);
        if self.made_up {
            command.env("HOME", &self.dir).env("CODEX_HOME", self.dir.join(".codex")).env_remove("CLAUDE_CONFIG_DIR");
        }
        let done = command.output().map_err(|error| format!("{name} couldn’t be started: {error}"))?;
        match done.status.success() {
            true => Ok(()),
            false => {
                let said = String::from_utf8_lossy(&done.stderr);
                let said = said.lines().find(|line| !line.trim().is_empty()).unwrap_or("it stopped");
                Err(format!("{name}: {}", said.trim()))
            }
        }
    }
}

/// The command to type instead, for an app whose own command couldn't be found or run.
pub fn command(app: App, server: &Path) -> Option<String> {
    match app {
        App::ClaudeCode => Some(format!("claude mcp add --scope user {NAME} -- {}", quoted(server))),
        App::Codex => Some(format!("codex mcp add {NAME} -- {}", quoted(server))),
        _ => None,
    }
}

/// Quits the Claude app and opens it again, so it reads its list of servers again. Waits for it.
pub fn restart_claude() -> Result<(), String> {
    let running =
        || Command::new("/usr/bin/pgrep").args(["-x", "Claude"]).output().is_ok_and(|out| out.status.success());
    let _ = Command::new("/usr/bin/osascript").args(["-e", "quit app \"Claude\""]).status();
    let since = Instant::now();
    while running() && since.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(300));
    }
    if running() {
        return Err("Claude didn’t quit. Quit it and open it again".into());
    }
    match Command::new("/usr/bin/open").args(["-a", "Claude"]).status() {
        Ok(status) if status.success() => Ok(()),
        _ => Err("Claude couldn’t be opened again".into()),
    }
}

/// A path as a terminal reads it.
fn quoted(path: &Path) -> String {
    let path = path.to_string_lossy();
    match path.contains(|c: char| c.is_whitespace() || "'\"\\$`".contains(c)) {
        true => format!("'{}'", path.replace('\'', r"'\''")),
        false => path.to_string(),
    }
}

/// `text` for the inside of a link: all but letters, digits and `-_.~` as %XX.
fn escaped(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The settings file at `file` lists Loudpaper, starting this server.
fn listed(file: &Path, shape: Shape, server: &Path) -> bool {
    let Some(settings) = fs::read_to_string(file).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok())
    else {
        return false;
    };
    let entry = &shape.list().iter().fold(&settings, |at, name| &at[*name])[NAME];
    entry["command"] == shape.entry(server)["command"] && entry["enabled"] != false && entry["disabled"] != true
}

/// Codex's settings start this server as Loudpaper.
fn in_codex(text: &str, server: &Path) -> bool {
    let table = format!("[mcp_servers.{NAME}]");
    let Some((_, after)) = text.split_once(&table) else { return false };
    let own = after.split("\n[").next().unwrap_or_default();
    let quoted = serde_json::to_string(&server.to_string_lossy()).unwrap_or_default();
    own.lines().any(|line| line.trim_start().starts_with("command") && line.contains(&quoted))
}

/// Adds Loudpaper to the servers in the settings file at `file`, or takes it out with None, leaving all else in it as it
/// was.
fn change(file: &Path, shape: Shape, server: Option<&Path>) -> Result<(), String> {
    let before = match fs::read_to_string(file) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound && server.is_none() => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("Its settings couldn’t be read: {error}")),
    };
    let after = with_server(before.as_deref(), shape, server)?;
    let write = || -> io::Result<()> {
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        // a link to settings kept elsewhere stays a link: what it points to is changed
        let file = if before.is_some() { fs::canonicalize(file)? } else { file.to_path_buf() };
        // written whole, then swapped in: the app's settings are never left half written, and no more open than before
        let new = file.with_extension("json.loudpaper");
        fs::write(&new, after)?;
        if let Ok(was) = fs::metadata(&file) {
            fs::set_permissions(&new, was.permissions())?;
        }
        fs::rename(&new, &file)
    };
    write().map_err(|error| format!("Its settings couldn’t be saved: {error}"))
}

/// The settings `text`, with Loudpaper among the servers, or not with None. Only its own entry is written or taken out:
/// the rest stays letter for letter, as the order of things matters in some of these files.
fn with_server(text: Option<&str>, shape: Shape, server: Option<&Path>) -> Result<String, String> {
    let mut text = text.filter(|text| !text.trim().is_empty()).unwrap_or("{}\n").to_string();
    let mut expected: Value = serde_json::from_str(&text)
        .map_err(|error| format!("Its settings couldn’t be read, so they’re left as they are: {error}"))?;
    let mut servers = expected.as_object_mut().ok_or("Its settings aren’t as expected, so they’re left as they are")?;
    for name in shape.list() {
        let inside = servers.entry(*name).or_insert_with(|| json!({}));
        servers = inside.as_object_mut().ok_or("Its list of servers isn’t as expected, so it’s left as it is")?;
    }
    servers.remove(NAME_BEFORE);
    servers.remove(NAME);
    if let Some(server) = server {
        servers.insert(NAME.into(), shape.entry(server));
    }

    let mut open = text.find('{').unwrap_or_default();
    for name in shape.list() {
        if !members(&text, open).0.iter().any(|member| member.name == *name) {
            insert(&mut text, open, name, &json!({}));
        }
        let (members, _) = members(&text, open);
        // the last, when there are two of a name, as when it's read
        open = members.iter().rfind(|member| member.name == *name).map_or(open, |member| member.value.start);
    }
    for name in [NAME_BEFORE, NAME] {
        while remove(&mut text, open, name) {}
    }
    if let Some(server) = server {
        insert(&mut text, open, NAME, &shape.entry(server));
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(after) if after == expected => Ok(text),
        _ => Err("Its settings aren’t as expected, so they’re left as they are".into()),
    }
}

/// One name and value of a JSON object, by where they are in its text.
struct Member {
    name: String,
    start: usize,
    value: Range<usize>,
}

fn after_space(text: &str, from: usize) -> usize {
    from + text[from..].len() - text[from..].trim_start().len()
}

/// Where the value beginning at `from` ends, in JSON known to be right.
fn value_end(text: &str, from: usize) -> usize {
    let (mut depth, mut quoted, mut escaped) = (0, false, false);
    for (n, byte) in text.bytes().enumerate().skip(from) {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => {
                quoted = !quoted;
                if !quoted && depth == 0 {
                    return n + 1;
                }
            }
            _ if quoted => {}
            b'{' | b'[' => depth += 1,
            // of what a number or a word is in
            b'}' | b']' | b',' if depth == 0 => return n,
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return n + 1;
                }
            }
            _ if depth == 0 && byte.is_ascii_whitespace() => return n,
            _ => {}
        }
    }
    text.len()
}

/// What's in the object whose `{` is at `open`, and where its `}` is, in JSON known to be right.
fn members(text: &str, open: usize) -> (Vec<Member>, usize) {
    let mut members = Vec::new();
    let mut at = after_space(text, open + 1);
    while text[at..].starts_with('"') {
        let named = value_end(text, at);
        let colon = after_space(text, named);
        let start = after_space(text, colon + 1);
        let end = value_end(text, start);
        let name = serde_json::from_str(&text[at..named]).unwrap_or_default();
        members.push(Member { name, start: at, value: start..end });
        at = after_space(text, end);
        if text[at..].starts_with(',') {
            at = after_space(text, at + 1);
        }
    }
    (members, at)
}

/// Takes `name` out of the object at `open`. Whether it was there.
fn remove(text: &mut String, open: usize, name: &str) -> bool {
    let (members, close) = members(text, open);
    let Some(n) = members.iter().position(|member| member.name == name) else { return false };
    let gone = match (n.checked_sub(1).map(|before| &members[before]), members.get(n + 1)) {
        (Some(before), _) => before.value.end..members[n].value.end,
        (None, Some(next)) => members[n].start..next.start,
        (None, None) => open + 1..close,
    };
    text.replace_range(gone, "");
    true
}

/// Puts `name` last in the object at `open`, spaced as the rest of it is.
fn insert(text: &mut String, open: usize, name: &str, value: &Value) {
    let (members, close) = members(text, open);
    let line = text[..open].rfind('\n').map_or(0, |n| n + 1);
    let outer: String = text[line..].chars().take_while(|c| matches!(c, ' ' | '\t')).collect();
    let space = match members.last() {
        Some(last) => {
            let before = text[..last.start].trim_end().len();
            text[before..last.start].to_string()
        }
        None => format!("\n{outer}  "),
    };
    let value = match space.rsplit_once('\n') {
        Some((_, inner)) => {
            serde_json::to_string_pretty(value).unwrap_or_default().replace('\n', &format!("\n{inner}"))
        }
        None => value.to_string(),
    };
    let new = format!("{space}\"{name}\": {value}");
    match members.last() {
        Some(last) => text.insert_str(last.value.end, &format!(",{new}")),
        None => text.replace_range(open + 1..close, &format!("{new}\n{outer}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: &str = "/Applications/Loudpaper.app/Contents/MacOS/loudpaper-mcp";

    fn made_up(name: &str) -> Home {
        let dir = std::env::temp_dir().join(format!("loudpaper-ai-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Home::made_up(&dir)
    }

    /// A stand-in for `claude` or `codex` that keeps what it's told in a file of its own.
    fn program(home: &Home, name: &str) {
        let bin = home.dir.join(".local/bin");
        fs::create_dir_all(&bin).unwrap();
        let script = format!(
            "#!/bin/sh\nf=\"$HOME/{name}-said\"\ntouch \"$f\"\ncase \"$2\" in\n  add) echo \"$@\" >> \"$f\" ;;\n  \
             remove) grep -v ' loudpaper ' \"$f\" > \"$f.new\"; mv \"$f.new\" \"$f\" ;;\nesac\nexit 0\n"
        );
        fs::write(bin.join(name), script).unwrap();
        Command::new("chmod").arg("+x").arg(bin.join(name)).status().unwrap();
    }

    #[test]
    fn connecting_again_takes_the_old_name_out() {
        let before = r#"{"mcpServers": {"sayvis": {"command": "/x"}, "figma": {"command": "npx"}}}"#;
        let after: Value =
            serde_json::from_str(&with_server(Some(before), Shape::Usual, Some(Path::new(SERVER))).unwrap()).unwrap();
        assert_eq!(after, json!({"mcpServers": {"loudpaper": {"command": SERVER}, "figma": {"command": "npx"}}}));
    }

    #[test]
    fn one_click_connects_each_app_and_another_takes_it_out() {
        let home = made_up("connect");
        let server = Path::new(SERVER);
        assert!(APPS.iter().all(|&app| !home.has(app) && !home.connected(app, server)), "a Mac with none of them");

        fs::create_dir_all(home.dir.join("Applications/Claude.app")).unwrap();
        let theirs = r#"{"globalShortcut": "Alt+Space", "mcpServers": {"files": {"command": "npx"}}}"#;
        fs::create_dir_all(home.claude_desktop().parent().unwrap()).unwrap();
        fs::write(home.claude_desktop(), theirs).unwrap();
        program(&home, "claude");
        assert!(home.has(App::Claude) && home.has(App::ClaudeCode));

        home.connect(App::Claude, server).unwrap();
        assert!(home.connected(App::Claude, server));
        let said = fs::read_to_string(home.dir.join("claude-said")).unwrap();
        assert_eq!(said.trim(), format!("mcp add --scope user loudpaper -- {SERVER}"), "its Code tab too");
        let kept: Value = serde_json::from_str(&fs::read_to_string(home.claude_desktop()).unwrap()).unwrap();
        assert_eq!(kept["globalShortcut"], "Alt+Space");
        assert_eq!(kept["mcpServers"]["files"]["command"], "npx");
        assert!(
            !home.connected(App::Claude, Path::new("/elsewhere/loudpaper-mcp")),
            "an old copy of Loudpaper isn't it"
        );

        home.connect(App::Claude, server).unwrap();
        let said = fs::read_to_string(home.dir.join("claude-said")).unwrap();
        assert_eq!(said.lines().count(), 1, "connecting again leaves one");

        home.disconnect(App::Claude).unwrap();
        assert!(!home.connected(App::Claude, server));
        let kept: Value = serde_json::from_str(&fs::read_to_string(home.claude_desktop()).unwrap()).unwrap();
        assert_eq!(kept["mcpServers"]["files"]["command"], "npx", "only Loudpaper goes");
        assert!(fs::read_to_string(home.dir.join("claude-said")).unwrap().trim().is_empty());

        assert!(home.connect(App::Codex, server).is_err(), "not on this Mac");
        program(&home, "codex");
        home.connect(App::Codex, server).unwrap();
        assert!(fs::read_to_string(home.dir.join("codex-said")).unwrap().contains("mcp add loudpaper -- "));

        home.connect(App::Cursor, server).unwrap();
        assert!(home.connected(App::Cursor, server) && home.has(App::Cursor));
        home.disconnect(App::Cursor).unwrap();
        assert!(!home.connected(App::Cursor, server));

        let real = Home { dir: home.dir.clone(), made_up: false };
        let copy = Path::new("/private/tmp/try/target/debug/loudpaper-mcp");
        assert!(real.connect(App::Cursor, copy).is_err(), "a copy being tried out never adds itself");
        let _ = fs::remove_dir_all(&home.dir);
    }

    #[test]
    fn opencode_gemini_and_vs_code_are_each_told_in_their_own_way() {
        let home = made_up("more");
        let server = Path::new(SERVER);
        program(&home, "opencode");
        program(&home, "gemini");
        fs::create_dir_all(home.dir.join("Applications/Visual Studio Code.app")).unwrap();
        // the order of its rules is what they mean
        let rules = "{\n  \"permission\": {\"*\": \"ask\", \"bash\": \"allow\"},\n  \"model\": \"x\"\n}\n";
        fs::create_dir_all(home.opencode().parent().unwrap()).unwrap();
        fs::write(home.opencode(), rules).unwrap();
        for app in [App::OpenCode, App::Gemini, App::VsCode] {
            assert!(home.has(app) && !home.connected(app, server));
            home.connect(app, server).unwrap();
            assert!(home.connected(app, server), "{app:?}");
        }
        let read = |file: PathBuf| serde_json::from_str::<Value>(&fs::read_to_string(file).unwrap()).unwrap();
        let entry = json!({"type": "local", "command": [SERVER], "enabled": true});
        assert_eq!(read(home.opencode())["mcp"]["loudpaper"], entry);
        assert_eq!(read(home.gemini()), json!({"mcpServers": {"loudpaper": {"command": SERVER}}}));
        assert_eq!(read(home.vs_code())["servers"]["loudpaper"], json!({"type": "stdio", "command": SERVER}));
        let text = fs::read_to_string(home.opencode()).unwrap();
        assert!(text.starts_with(rules.trim_end_matches("\n}\n")), "all else is as it was: {text}");
        for app in [App::OpenCode, App::Gemini, App::VsCode] {
            home.disconnect(app).unwrap();
            assert!(!home.connected(app, server), "{app:?}");
        }

        // OpenCode 2 has them one deeper
        fs::write(home.opencode(), r#"{"mcp": {"servers": {"x": {"type": "local", "command": ["y"]}}}}"#).unwrap();
        home.connect(App::OpenCode, server).unwrap();
        assert_eq!(read(home.opencode())["mcp"]["servers"]["loudpaper"]["command"], json!([SERVER]));
        assert!(home.connected(App::OpenCode, server));
        fs::remove_dir_all(&home.dir).unwrap();
    }

    #[test]
    fn only_loudpapers_own_entry_is_written_whatever_the_file_looks_like() {
        let server = Some(Path::new(SERVER));
        for before in [
            "{}",
            "{\"mcpServers\":{}}",
            "{\"mcpServers\":{\"b\":{\"command\":\"q\\\"}{\"},\"a\":{\"command\":\"y\"}},\"z\":[1,{\"k\":null}]}",
            "{\n\t\"z\": \"}\",\n\t\"mcpServers\": {\n\t\t\"b\": {\"command\": \"ক\"}\n\t},\n\t\"a\": -1.5e3\n}\n",
        ] {
            let with = with_server(Some(before), Shape::Usual, server).unwrap();
            assert_eq!(with_server(Some(&with), Shape::Usual, server).unwrap(), with, "twice is once");
            let without = with_server(Some(&with), Shape::Usual, None).unwrap();
            if before.contains("\"b\"") {
                assert_eq!(without, before, "taken out, it's as it was");
            }
        }
    }

    #[test]
    fn codexs_settings_are_read_for_loudpaper() {
        let server = Path::new(SERVER);
        let text = "model = \"x\"\n\n[mcp_servers.figma]\ncommand = \"npx\"\n\n[mcp_servers.loudpaper]\ncommand = \
                    \"/Applications/Loudpaper.app/Contents/MacOS/loudpaper-mcp\"\nargs = []\n";
        assert!(in_codex(text, server));
        assert!(!in_codex(&text.replace("[mcp_servers.loudpaper]", "[mcp_servers.other]"), server));
        let elsewhere = "[mcp_servers.loudpaper]\ncommand = \"/old/loudpaper-mcp\"\n[mcp_servers.x]\ncommand = \
                         \"/Applications/Loudpaper.app/Contents/MacOS/loudpaper-mcp\"\n";
        assert!(!in_codex(elsewhere, server), "only Loudpaper's own table counts");
    }

    #[test]
    fn a_settings_file_it_cant_read_is_never_written_over() {
        let server = Some(Path::new(SERVER));
        assert!(with_server(Some("{ not json"), Shape::Usual, server).is_err());
        assert!(with_server(Some("[1, 2]"), Shape::Usual, server).is_err());
        assert!(with_server(Some(r#"{"mcpServers": 3}"#), Shape::Usual, server).is_err());
        let made: Value = serde_json::from_str(&with_server(None, Shape::Usual, server).unwrap()).unwrap();
        assert_eq!(made, json!({"mcpServers": {"loudpaper": {"command": SERVER}}}));
    }

    #[test]
    fn each_app_is_opened_with_the_question_written_in() {
        let prompt = prompt("Booking page & photos", "loudpaper://meeting/Meeting%202026-12-16%2011.05");
        assert!(prompt.contains("Loudpaper meeting “Booking page & photos”"));
        let link = App::Claude.ask(&prompt).unwrap();
        assert!(link.starts_with("claude://claude.ai/new?q=Read%20my%20Loudpaper%20meeting%20%E2%80%9CBooking"));
        assert!(link.contains("%26") && link.contains("loudpaper%3A%2F%2Fmeeting%2FMeeting%25202026"), "{link}");
        assert!(App::Codex.ask(&prompt).unwrap().starts_with("codex://new?prompt=Read%20my"));
        assert!(App::ClaudeCode.ask(&prompt).unwrap().starts_with("claude://code/new?q="));
        let server = Path::new("/Users/a b/loudpaper-mcp");
        assert_eq!(command(App::Codex, server).unwrap(), "codex mcp add loudpaper -- '/Users/a b/loudpaper-mcp'");
        assert_eq!(command(App::Claude, server), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_settings_file_stays_linked_and_as_private_as_it_was() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = std::env::temp_dir().join(format!("loudpaper-linked-{}", std::process::id()));
        fs::create_dir_all(dir.join("dotfiles")).unwrap();
        let real = dir.join("dotfiles/mcp.json");
        fs::write(&real, r#"{"mcpServers":{"files":{"command":"npx"}}}"#).unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.join("mcp.json");
        symlink(&real, &link).unwrap();
        change(&link, Shape::Usual, Some(Path::new("/Applications/Loudpaper.app/Contents/MacOS/loudpaper-mcp")))
            .unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        let text = fs::read_to_string(&real).unwrap();
        assert!(text.contains("loudpaper") && text.contains("npx"), "{text}");
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
        fs::remove_dir_all(&dir).unwrap();
    }
}
