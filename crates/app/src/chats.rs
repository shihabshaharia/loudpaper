// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! What was asked on the Ask page and beside a meeting, and the answers, kept between runs. In one file beside the
//! settings, only on this Mac and only this person's to read. Nothing here is logged or sent. What was asked in another
//! app is kept without its answer, which is there.

use crate::{meetings_window::notes::When, settings};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const FILE: &str = "Chats.json";
/// The oldest go first.
const KEPT: usize = 300;

/// What a chat is about. A meeting by its file's name, which stays when it's renamed or moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    All,
    /// By its path from the meetings folder.
    Folder(String),
    Meeting(String),
}

/// A meeting an answer came from, with its title then: it may be gone since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub meeting: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub from: Vec<Source>,
    /// Their own AI app that answered it here. None for Loudpaper.
    pub by: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub question: String,
    /// None when it was asked in another app, or wasn't answered.
    pub reply: Option<Reply>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chat {
    pub id: u64,
    /// When the last question was asked.
    pub at: Option<When>,
    /// The app it was asked in, by name; None for Loudpaper itself.
    pub app: Option<String>,
    pub about: About,
    /// The title of the meeting it's about, as it was.
    pub title: Option<String>,
    pub turns: Vec<Turn>,
}

impl Chat {
    fn to_json(&self) -> Value {
        let about = match &self.about {
            About::All => Value::Null,
            About::Folder(name) => json!({"folder": name}),
            About::Meeting(of) => json!({"meeting": of, "title": self.title}),
        };
        let turns = self.turns.iter().map(|turn| {
            let reply = turn.reply.as_ref().map(|reply| {
                let from = reply.from.iter().map(|source| json!({"meeting": source.meeting, "title": source.title}));
                json!({"text": reply.text, "from": from.collect::<Vec<_>>(), "by": reply.by})
            });
            json!({"asked": turn.question, "answer": reply})
        });
        json!({
            "id": self.id,
            "at": self.at.map(When::stamp),
            "app": self.app,
            "about": about,
            "turns": turns.collect::<Vec<_>>(),
        })
    }

    fn parse(chat: &Value) -> Option<Self> {
        let text = |value: &Value| value.as_str().map(String::from);
        let about = &chat["about"];
        let turn = |turn: &Value| {
            let source =
                |source: &Value| Some(Source { meeting: text(&source["meeting"])?, title: text(&source["title"])? });
            let reply = match &turn["answer"] {
                Value::Null => None,
                reply => Some(Reply {
                    text: text(&reply["text"])?,
                    from: reply["from"].as_array()?.iter().map(source).collect::<Option<_>>()?,
                    by: text(&reply["by"]),
                }),
            };
            Some(Turn { question: text(&turn["asked"])?, reply })
        };
        Some(Self {
            id: chat["id"].as_u64()?,
            at: chat["at"].as_str().and_then(|at| When::from_name(&format!("Meeting {at}"))),
            app: text(&chat["app"]),
            about: match (text(&about["meeting"]), text(&about["folder"])) {
                (Some(of), _) => About::Meeting(of),
                (_, Some(name)) => About::Folder(name),
                _ if about.is_null() => About::All,
                _ => return None,
            },
            title: text(&about["title"]),
            turns: chat["turns"].as_array()?.iter().map(turn).collect::<Option<_>>()?,
        })
    }
}

/// A chat deleted a moment ago, and where in the list it was.
type Deleted = (usize, Chat);

/// All of them, the last asked first.
pub struct Chats {
    file: Option<PathBuf>,
    all: Vec<Chat>,
    /// The number the last one got: never given again while the app runs, or a late answer would go in another chat.
    last: u64,
    /// The file is there and can't be read: it's left as it is, and what's asked now is only kept until this closes.
    unread: bool,
    deleted: Option<Deleted>,
}

fn read(file: &Path) -> io::Result<Vec<Chat>> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let not_ours = || io::Error::other("it isn't what Loudpaper wrote there");
    let all: Value = serde_json::from_slice(&bytes).map_err(|_| not_ours())?;
    // one that can't be read would be lost the next time all of them are written: so none are read
    all["chats"].as_array().and_then(|all| all.iter().map(Chat::parse).collect()).ok_or_else(not_ours)
}

impl Chats {
    pub fn load() -> Self {
        Self::of(settings::beside(FILE))
    }

    fn of(file: Option<PathBuf>) -> Self {
        let read = file.as_deref().map_or(Ok(Vec::new()), read);
        if let Err(error) = &read {
            eprintln!("chats: {error}");
        }
        let unread = read.is_err();
        let all = read.unwrap_or_default();
        let last = all.iter().map(|chat| chat.id).max().unwrap_or_default();
        Self { file, last, all, unread, deleted: None }
    }

    /// The last asked first.
    pub fn all(&self) -> &[Chat] {
        &self.all
    }

    pub fn get(&self, id: u64) -> Option<&Chat> {
        self.all.iter().find(|chat| chat.id == id)
    }

    /// The last one about this that Loudpaper answered.
    pub fn last_about(&self, about: &About) -> Option<&Chat> {
        self.all.iter().find(|chat| chat.about == *about && chat.app.is_none())
    }

    /// Earlier chats are there and can't be read.
    pub fn unread(&self) -> bool {
        self.unread
    }

    /// Keeps a question that was just asked: the next one of the chat `on`, or the first of a new one. The chat it's in.
    pub fn ask(&mut self, on: Option<u64>, new: Chat) -> (u64, io::Result<()>) {
        let place = on.and_then(|id| self.all.iter().position(|chat| chat.id == id));
        let chat = match place.map(|place| self.all.remove(place)) {
            Some(mut chat) => {
                chat.at = new.at;
                chat.turns.extend(new.turns);
                chat
            }
            None => {
                self.last += 1;
                Chat { id: self.last, ..new }
            }
        };
        let id = chat.id;
        self.all.insert(0, chat);
        self.all.truncate(KEPT);
        (id, self.save())
    }

    /// The `turn`th question of a chat was answered. Nothing if the chat was deleted meanwhile.
    pub fn answered(&mut self, id: u64, turn: usize, reply: Reply) -> io::Result<()> {
        let turns = self.all.iter_mut().find(|chat| chat.id == id).map(|chat| &mut chat.turns);
        let Some(turn) = turns.and_then(|turns| turns.get_mut(turn)) else { return Ok(()) };
        turn.reply = Some(reply);
        self.save()
    }

    pub fn delete(&mut self, id: u64) -> io::Result<()> {
        let Some(place) = self.all.iter().position(|chat| chat.id == id) else { return Ok(()) };
        let chat = self.all.remove(place);
        let saved = self.save();
        match saved {
            Ok(()) => self.deleted = Some((place, chat)),
            // still in the file, so still here
            Err(_) => self.all.insert(place, chat),
        }
        saved
    }

    /// Puts back the one deleted last.
    pub fn undo(&mut self) -> io::Result<()> {
        let Some((place, chat)) = self.deleted.take() else { return Ok(()) };
        self.all.insert(place.min(self.all.len()), chat);
        self.save()
    }

    /// One can be put back.
    pub fn can_undo(&self) -> bool {
        self.deleted.is_some()
    }

    /// It can't any more: nothing of it is left.
    pub fn forget_deleted(&mut self) {
        self.deleted = None;
    }

    /// Chats about a folder, or one inside it, go on under its new name.
    pub fn renamed(&mut self, from: &str, to: &str) -> io::Result<()> {
        let mut any = false;
        for chat in &mut self.all {
            let About::Folder(name) = &mut chat.about else { continue };
            let Some(rest) = name.strip_prefix(from).filter(|rest| rest.is_empty() || rest.starts_with('/')) else {
                continue;
            };
            *name = format!("{to}{rest}");
            any = true;
        }
        if any { self.save() } else { Ok(()) }
    }

    fn save(&self) -> io::Result<()> {
        if self.unread {
            return Ok(());
        }
        let file = self.file.as_ref().ok_or_else(|| io::Error::other("no folder for it"))?;
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let all = json!({"chats": self.all.iter().map(Chat::to_json).collect::<Vec<_>>()});
        // written whole, then swapped in, and nobody else's to read from the first
        let new = file.with_extension("new");
        let _ = fs::remove_file(&new);
        let mut options = fs::File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&new)?.write_all(all.to_string().as_bytes())?;
        fs::rename(new, file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("loudpaper-chats-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
        fn file(&self) -> PathBuf {
            self.0.join(FILE)
        }
        fn open(&self) -> Chats {
            Chats::of(Some(self.file()))
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn asked(question: &str, about: About, app: Option<&str>) -> Chat {
        let title = matches!(about, About::Meeting(_)).then(|| "Launch plan".to_string());
        let turns = vec![Turn { question: question.into(), reply: None }];
        let at = When::from_name("Meeting 2026-12-30 14.12");
        Chat { id: 0, at, app: app.map(String::from), about, title, turns }
    }

    fn reply(text: &str) -> Reply {
        let from = vec![Source { meeting: "Meeting 2026-12-29 11.00".into(), title: "Launch \"plan\"".into() }];
        Reply { text: text.into(), from, by: Some("Claude".into()) }
    }

    #[test]
    fn what_was_asked_is_there_the_next_time_the_last_asked_first() {
        let folder = Folder::new("kept");
        let mut chats = folder.open();
        let (first, saved) = chats.ask(None, asked("What did Riley say?\nAnd when?", About::All, None));
        saved.unwrap();
        chats.answered(first, 0, reply("**Friday** [1]\n- দাম কাল")).unwrap();
        let meeting = About::Meeting("Meeting 2026-12-29 11.00".into());
        let (second, _) = chats.ask(None, asked("Sum it up", meeting.clone(), None));
        let (third, _) =
            chats.ask(None, asked("Write the email", About::Folder("Clients/Acme".into()), Some("Claude")));
        assert!(first != second && second != third);
        // a follow-up goes on the chat it's asked in, which comes first again
        assert_eq!(chats.ask(Some(first), asked("And what did I promise?", About::All, None)).0, first);
        let again = folder.open();
        assert_eq!(again.all(), chats.all());
        assert_eq!(again.all().iter().map(|chat| chat.id).collect::<Vec<_>>(), [first, third, second]);
        assert_eq!(again.get(first).unwrap().turns.len(), 2);
        assert_eq!(again.get(first).unwrap().turns[0].reply, Some(reply("**Friday** [1]\n- দাম কাল")));
        assert_eq!(again.last_about(&meeting).map(|chat| chat.id), Some(second));
        assert_eq!(again.last_about(&About::Folder("Clients/Acme".into())), None, "its answer is in Claude");
    }

    #[cfg(unix)]
    #[test]
    fn only_this_person_can_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let folder = Folder::new("private");
        // left from a crash, and open to all
        fs::write(folder.file().with_extension("new"), "old").unwrap();
        folder.open().ask(None, asked("What?", About::All, None)).1.unwrap();
        assert_eq!(fs::metadata(folder.file()).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!folder.file().with_extension("new").exists());
    }

    #[test]
    fn one_that_cant_be_read_is_never_written_over() {
        for (name, there) in [
            ("broken", "{\"chats\": [{"),
            ("other", "{\"notes\": []}"),
            ("newer", "{\"chats\": [{\"id\": 1, \"about\": {\"person\": \"Riley\"}, \"turns\": []}]}"),
        ] {
            let folder = Folder::new(name);
            fs::write(folder.file(), there).unwrap();
            let mut chats = folder.open();
            assert!(chats.unread() && chats.all().is_empty());
            let (id, saved) = chats.ask(None, asked("What?", About::All, None));
            saved.unwrap();
            chats.answered(id, 0, reply("That.")).unwrap();
            assert_eq!(chats.all().len(), 1, "there until the app closes");
            chats.delete(id).unwrap();
            chats.undo().unwrap();
            assert_eq!(fs::read_to_string(folder.file()).unwrap(), there);
        }
        assert!(!Folder::new("none").open().unread());
    }

    #[test]
    fn a_deleted_one_is_gone_from_the_file_and_can_be_put_back_where_it_was() {
        let folder = Folder::new("deleted");
        let mut chats = folder.open();
        let ids: Vec<u64> = ["One", "Two", "Three"].map(|q| chats.ask(None, asked(q, About::All, None)).0).to_vec();
        chats.delete(ids[1]).unwrap();
        assert!(chats.can_undo());
        assert!(!fs::read_to_string(folder.file()).unwrap().contains("Two"));
        // answered after it was deleted
        chats.answered(ids[1], 0, reply("Late.")).unwrap();
        assert!(!fs::read_to_string(folder.file()).unwrap().contains("Late"));
        chats.undo().unwrap();
        assert_eq!(folder.open().all().iter().map(|chat| chat.id).collect::<Vec<_>>(), [ids[2], ids[1], ids[0]]);
        // its number isn't given to another, which would get its answer
        chats.delete(ids[2]).unwrap();
        let (new, _) = chats.ask(None, asked("Four", About::All, None));
        assert!(!ids.contains(&new));
        chats.undo().unwrap();
        assert_eq!(chats.all().len(), 4);
        chats.delete(new).unwrap();
        chats.delete(ids[0]).unwrap();
        chats.forget_deleted();
        assert!(!chats.can_undo());
        chats.undo().unwrap();
        assert_eq!(folder.open().all().len(), 2);
    }

    #[test]
    fn a_folders_chats_go_with_its_name_and_the_oldest_go_first() {
        let folder = Folder::new("renamed");
        let mut chats = folder.open();
        for name in ["Clients", "Clients/Acme", "Clients too"] {
            chats.ask(None, asked("What?", About::Folder(name.into()), None)).1.unwrap();
        }
        chats.renamed("Clients", "Customers").unwrap();
        let names: Vec<_> = folder.open().all().iter().map(|chat| chat.about.clone()).collect();
        assert_eq!(names, ["Clients too", "Customers/Acme", "Customers"].map(|name| About::Folder(name.into())));
        chats.file = None;
        chats.unread = true;
        for _ in 0..KEPT {
            chats.ask(None, asked("More", About::All, None)).1.unwrap();
        }
        assert_eq!(chats.all().len(), KEPT);
        assert!(chats.all().iter().all(|chat| chat.about == About::All));
    }
}
