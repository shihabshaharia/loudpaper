//! Connecting AI apps to the meetings, so they can read them: Claude, Claude Code, Codex and Cursor are each told how
//! to start `loudpaper-mcp`, the server that lets them. One click does it: Claude's and Cursor's settings files are added
//! to, and Claude Code's and Codex's own `mcp add` is run. Whether the server answers is up to Loudpaper's own setting,
//! which connecting turns on.
//!
//! Connecting and disconnecting wait on files and other programs: call them off the window's thread. Whether an app is
//! connected is read from its settings files, quickly.

use crate::look::Logo;
use serde_json::{Value, json};
use std::{
    fs, io,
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
}

impl App {
    pub fn logo(self) -> Logo {
        match self {
            Self::Claude => Logo::Claude,
            Self::ClaudeCode => Logo::ClaudeCode,
            Self::Codex => Logo::Codex,
            Self::Cursor => Logo::Cursor,
        }
    }
}

pub const APPS: [App; 4] = [App::Claude, App::ClaudeCode, App::Codex, App::Cursor];

impl App {
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
        }
    }

    /// What it is, for someone who may not know.
    pub fn about(self) -> &'static str {
        match self {
            Self::Claude => "The Claude app, for chats and its Code tab",
            Self::ClaudeCode => "Claude in the terminal",
            Self::Codex => "OpenAI’s Codex app and command line",
            Self::Cursor => "The code editor",
        }
    }

    /// A link that opens it with `prompt` written in, ready to send.
    pub fn ask(self, prompt: &str) -> String {
        let prompt = escaped(prompt);
        match self {
            Self::Claude => format!("claude://claude.ai/new?q={prompt}"),
            Self::ClaudeCode => format!("claude://code/new?q={prompt}"),
            Self::Codex => format!("codex://new?prompt={prompt}"),
            Self::Cursor => format!("cursor://anysphere.cursor-deeplink/prompt?text={prompt}"),
        }
    }
}

/// What's asked about one meeting, naming Loudpaper so the AI app doesn't look for it elsewhere.
pub fn prompt(title: &str, link: &str) -> String {
    format!(
        "Read my Loudpaper meeting “{title}” ({link}) with the Loudpaper tools, then tell me the main points and what I \
         need to do next."
    )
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

    fn codex(&self) -> PathBuf {
        self.dir.join(".codex/config.toml")
    }

    fn cursor(&self) -> PathBuf {
        self.dir.join(".cursor/mcp.json")
    }

    fn applications(&self) -> PathBuf {
        match self.made_up {
            true => self.dir.join("Applications"),
            false => PathBuf::from("/Applications"),
        }
    }

    /// A command-line program, wherever it was put: an app opened from the Finder isn't told the terminal's PATH.
    fn program(&self, name: &str) -> Option<PathBuf> {
        let mut places = vec![self.dir.join(".local/bin")];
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
        }
    }

    /// It's been told to start this server.
    pub fn connected(&self, app: App, server: &Path) -> bool {
        match app {
            App::Claude => listed(&self.claude_desktop(), server),
            App::ClaudeCode => listed(&self.claude_code(), server),
            App::Codex => fs::read_to_string(self.codex()).is_ok_and(|text| in_codex(&text, server)),
            App::Cursor => listed(&self.cursor(), server),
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
                change(&self.claude_desktop(), Some(server))?;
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
            App::Cursor => change(&self.cursor(), Some(server)),
        }
    }

    pub fn disconnect(&self, app: App) -> Result<(), String> {
        match app {
            App::Claude => {
                change(&self.claude_desktop(), None)?;
                match self.program("claude") {
                    Some(_) => self.disconnect(App::ClaudeCode),
                    None => Ok(()),
                }
            }
            App::ClaudeCode => self.run("claude", &["mcp", "remove", "--scope", "user", NAME]),
            App::Codex => self.run("codex", &["mcp", "remove", NAME]),
            App::Cursor => change(&self.cursor(), None),
        }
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
        App::Claude | App::Cursor => None,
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
fn listed(file: &Path, server: &Path) -> bool {
    let Some(settings) = fs::read_to_string(file).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok())
    else {
        return false;
    };
    settings["mcpServers"][NAME]["command"].as_str() == Some(&*server.to_string_lossy())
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
fn change(file: &Path, server: Option<&Path>) -> Result<(), String> {
    let before = match fs::read_to_string(file) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound && server.is_none() => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("Its settings couldn’t be read: {error}")),
    };
    let after = with_server(before.as_deref(), server)?;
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

/// The settings `text`, with Loudpaper among the servers, or not with None.
fn with_server(text: Option<&str>, server: Option<&Path>) -> Result<String, String> {
    let mut settings = match text.filter(|text| !text.trim().is_empty()) {
        Some(text) => serde_json::from_str::<Value>(text)
            .map_err(|error| format!("Its settings couldn’t be read, so they’re left as they are: {error}"))?,
        None => json!({}),
    };
    let Some(all) = settings.as_object_mut() else {
        return Err("Its settings aren’t as expected, so they’re left as they are".into());
    };
    let servers = all.entry("mcpServers").or_insert_with(|| json!({}));
    let Some(servers) = servers.as_object_mut() else {
        return Err("Its list of servers isn’t as expected, so it’s left as it is".into());
    };
    servers.remove(NAME_BEFORE);
    match server {
        Some(server) => servers.insert(NAME.into(), json!({"command": server.to_string_lossy()})),
        None => servers.remove(NAME),
    };
    serde_json::to_string_pretty(&settings).map(|text| text + "\n").map_err(|error| error.to_string())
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
        let after: Value = serde_json::from_str(&with_server(Some(before), Some(Path::new(SERVER))).unwrap()).unwrap();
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
        assert!(with_server(Some("{ not json"), server).is_err());
        assert!(with_server(Some("[1, 2]"), server).is_err());
        assert!(with_server(Some(r#"{"mcpServers": 3}"#), server).is_err());
        let made: Value = serde_json::from_str(&with_server(None, server).unwrap()).unwrap();
        assert_eq!(made, json!({"mcpServers": {"loudpaper": {"command": SERVER}}}));
    }

    #[test]
    fn each_app_is_opened_with_the_question_written_in() {
        let prompt = prompt("Booking page & photos", "loudpaper://meeting/Meeting%202026-12-16%2011.05");
        assert!(prompt.contains("Loudpaper meeting “Booking page & photos”"));
        let link = App::Claude.ask(&prompt);
        assert!(link.starts_with("claude://claude.ai/new?q=Read%20my%20Loudpaper%20meeting%20%E2%80%9CBooking"));
        assert!(link.contains("%26") && link.contains("loudpaper%3A%2F%2Fmeeting%2FMeeting%25202026"), "{link}");
        assert!(App::Codex.ask(&prompt).starts_with("codex://new?prompt=Read%20my"));
        assert!(App::ClaudeCode.ask(&prompt).starts_with("claude://code/new?q="));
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
        change(&link, Some(Path::new("/Applications/Loudpaper.app/Contents/MacOS/loudpaper-mcp"))).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        let text = fs::read_to_string(&real).unwrap();
        assert!(text.contains("loudpaper") && text.contains("npx"), "{text}");
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
        fs::remove_dir_all(&dir).unwrap();
    }
}
