//! Chat transcripts: `.researchos/agents/sessions/<id>.jsonl`.
//! Line 1 = `AgentSession` JSON, then one `ChatMessage` per line (appended per message).
//! Sessions are private by default: `agents/sessions/` is added to `.researchos/.gitignore`.
//! Blocking I/O (call from `spawn_blocking`).

use std::collections::hash_map::RandomState;
use std::fs::OpenOptions;
use std::hash::BuildHasher;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use core_domain::{
    AgentProvider, AgentSession, AgentSessionSummary, AgentTranscript, ChatMessage, ChatRole,
    SessionId, UnixMillis,
};
use parking_lot::Mutex;

pub const SESSIONS_DIR: &str = ".researchos/agents/sessions";
pub const GITIGNORE_FILE: &str = ".researchos/.gitignore";
pub const GITIGNORE_ENTRY: &str = "agents/sessions/";
const TITLE_CHARS: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionError {
    #[error("session I/O error: {0}")]
    Io(String),
    #[error("session {0} not found")]
    NotFound(String),
    #[error("session id {0:?} is not a plain file name")]
    InvalidId(String),
    #[error("session {0} already exists")]
    Exists(String),
    #[error("corrupt session file {0}: {1}")]
    Corrupt(String, String),
}

fn io(e: std::io::Error) -> SessionError {
    SessionError::Io(e.to_string())
}

/// `s-<unix ms>-<4 random hex>`.
pub fn new_session_id(now: UnixMillis) -> SessionId {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let r = RandomState::new().hash_one((now, n, std::process::id())) & 0xffff;
    let id = format!("s-{now}-{r:04x}");
    // Provably infallible: `s-<digits>-<hex>` is non-empty, short, ASCII, no `/` or spaces.
    SessionId::try_from(id).expect("generated session ids are valid slugs")
}

/// First user message, single line, at most 60 chars.
pub fn title_of(messages: &[ChatMessage]) -> String {
    let first = messages
        .iter()
        .find(|m| m.role == ChatRole::User)
        .map(|m| m.text.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    if first.is_empty() {
        return "New chat".to_owned();
    }
    if first.chars().count() <= TITLE_CHARS {
        return first;
    }
    let mut t: String = first.chars().take(TITLE_CHARS - 1).collect();
    t.push('\u{2026}');
    t
}

/// Makes sure `.researchos/.gitignore` lists `agents/sessions/` (keeps existing lines).
pub fn ensure_gitignore(workspace_root: &Path) -> Result<(), SessionError> {
    let path = workspace_root.join(GITIGNORE_FILE);
    let existing = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(io(e)),
    };
    let present = existing.lines().any(|l| {
        let l = l.trim();
        l == GITIGNORE_ENTRY || l == "agents/sessions" || l == "/agents/sessions/"
    });
    if present {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let mut add = String::new();
    if !existing.is_empty() && !existing.ends_with('\n') {
        add.push('\n');
    }
    add.push_str(GITIGNORE_ENTRY);
    add.push('\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| f.write_all(add.as_bytes()))
        .map_err(io)
}

#[derive(Debug)]
pub struct SessionStore {
    root: PathBuf,
    dir: PathBuf,
    write: Mutex<()>,
}

fn check_id(id: &SessionId) -> Result<(), SessionError> {
    let s = id.as_str();
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !s.starts_with('.')
    {
        Ok(())
    } else {
        Err(SessionError::InvalidId(s.to_owned()))
    }
}

impl SessionStore {
    /// Store for the workspace at `workspace_root`; creates the directory and gitignore entry.
    pub fn open(workspace_root: &Path) -> Result<Self, SessionError> {
        let dir = workspace_root.join(SESSIONS_DIR);
        std::fs::create_dir_all(&dir).map_err(io)?;
        ensure_gitignore(workspace_root)?;
        Ok(Self {
            root: workspace_root.to_path_buf(),
            dir,
            write: Mutex::new(()),
        })
    }

    pub fn workspace_root(&self) -> &Path {
        &self.root
    }

    fn path(&self, id: &SessionId) -> Result<PathBuf, SessionError> {
        check_id(id)?;
        Ok(self.dir.join(format!("{id}.jsonl")))
    }

    fn header_line(session: &AgentSession) -> Result<String, SessionError> {
        serde_json::to_string(session).map_err(|e| SessionError::Io(e.to_string()))
    }

    /// Atomically creates a new transcript (fails if the id exists).
    pub fn create(&self, session: &AgentSession) -> Result<(), SessionError> {
        let path = self.path(&session.id)?;
        let mut tmp = tempfile::NamedTempFile::new_in(&self.dir).map_err(io)?;
        writeln!(tmp, "{}", Self::header_line(session)?).map_err(io)?;
        tmp.as_file().sync_data().map_err(io)?;
        tmp.persist_noclobber(&path).map_err(|e| {
            if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                SessionError::Exists(session.id.to_string())
            } else {
                io(e.error)
            }
        })?;
        Ok(())
    }

    /// Appends one message line.
    pub fn append(&self, id: &SessionId, message: &ChatMessage) -> Result<(), SessionError> {
        let path = self.path(id)?;
        let _g = self.write.lock();
        if !path.exists() {
            return Err(SessionError::NotFound(id.to_string()));
        }
        let mut line =
            serde_json::to_string(message).map_err(|e| SessionError::Io(e.to_string()))?;
        line.push('\n');
        let mut f = OpenOptions::new().append(true).open(&path).map_err(io)?;
        f.write_all(line.as_bytes()).map_err(io)?;
        f.sync_data().map_err(io)
    }

    /// Rewrites the header line (usage, pinned context, title) atomically, keeping messages.
    pub fn update_session(&self, session: &AgentSession) -> Result<(), SessionError> {
        let path = self.path(&session.id)?;
        let _g = self.write.lock();
        let text = std::fs::read_to_string(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => SessionError::NotFound(session.id.to_string()),
            _ => io(e),
        })?;
        let rest = text.split_once('\n').map_or("", |(_, r)| r);
        let mut tmp = tempfile::NamedTempFile::new_in(&self.dir).map_err(io)?;
        writeln!(tmp, "{}", Self::header_line(session)?).map_err(io)?;
        tmp.write_all(rest.as_bytes()).map_err(io)?;
        tmp.as_file().sync_data().map_err(io)?;
        tmp.persist(&path).map_err(|e| io(e.error))?;
        Ok(())
    }

    /// Sets a custom title on a session (trimmed; empty clears custom title back to auto).
    pub fn rename(&self, id: &SessionId, title: &str) -> Result<AgentSession, SessionError> {
        let normalized = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let custom = if normalized.is_empty() {
            None
        } else if normalized.chars().count() <= 120 {
            Some(normalized)
        } else {
            let mut t: String = normalized.chars().take(119).collect();
            t.push('\u{2026}');
            Some(t)
        };
        let mut t = self.load(id)?;
        t.session.title = custom;
        self.update_session(&t.session)?;
        Ok(t.session)
    }

    /// Deletes a session transcript file; returns `false` if it did not exist.
    pub fn delete(&self, id: &SessionId) -> Result<bool, SessionError> {
        let path = self.path(id)?;
        let _g = self.write.lock();
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io(e)),
        }
    }

    /// Loads a transcript; a partial (crash-truncated) last line is ignored.
    pub fn load(&self, id: &SessionId) -> Result<AgentTranscript, SessionError> {
        let path = self.path(id)?;
        let text = std::fs::read_to_string(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => SessionError::NotFound(id.to_string()),
            _ => io(e),
        })?;
        parse_transcript(&text).map_err(|why| SessionError::Corrupt(id.to_string(), why))
    }

    /// All sessions, most recently updated first. `provider_id` maps a session's provider
    /// to its registry id (`compat:<name>` needs the hub's endpoint table).
    pub fn list(
        &self,
        provider_id: impl Fn(&AgentProvider) -> String,
    ) -> Result<Vec<AgentSessionSummary>, SessionError> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&self.dir).map_err(io)? {
            let path = entry.map_err(io)?.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(t) = parse_transcript(&text) else {
                continue; // unreadable files are skipped, not fatal for the list
            };
            out.push(AgentSessionSummary {
                id: t.session.id.clone(),
                title: t
                    .session
                    .title
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map_or_else(|| title_of(&t.messages), str::to_owned),
                provider_id: provider_id(&t.session.provider),
                model: t.session.model.clone(),
                messages: u32::try_from(t.messages.len()).unwrap_or(u32::MAX),
                updated: t.messages.last().map_or(t.session.started_at, |m| m.at),
            });
        }
        out.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
        Ok(out)
    }
}

fn parse_transcript(text: &str) -> Result<AgentTranscript, String> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header = lines.next().ok_or("empty file")?;
    let session: AgentSession = serde_json::from_str(header).map_err(|e| e.to_string())?;
    let rest: Vec<&str> = lines.collect();
    let mut messages = Vec::with_capacity(rest.len());
    for (i, line) in rest.iter().enumerate() {
        match serde_json::from_str::<ChatMessage>(line) {
            Ok(m) => messages.push(m),
            Err(_) if i + 1 == rest.len() => {} // partial last line after a crash
            Err(e) => return Err(format!("line {}: {e}", i + 2)),
        }
    }
    Ok(AgentTranscript { session, messages })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_domain::TokenUsage;

    fn session(id: &str, started: UnixMillis) -> AgentSession {
        AgentSession {
            id: id.parse().expect("id"),
            workspace: "ws".parse().expect("id"),
            provider: AgentProvider::Anthropic,
            model: "claude-opus-5-5".into(),
            title: None,
            context: vec![],
            usage: TokenUsage::default(),
            started_at: started,
        }
    }

    fn msg(role: ChatRole, text: &str, at: UnixMillis) -> ChatMessage {
        ChatMessage {
            role,
            text: text.into(),
            native: None,
            at,
        }
    }

    #[test]
    fn ids_are_well_formed_and_distinct() {
        let a = new_session_id(1_700_000_000_123);
        let b = new_session_id(1_700_000_000_123);
        assert_ne!(a, b);
        let s = a.as_str();
        assert!(
            s.starts_with("s-1700000000123-") && s.len() == "s-1700000000123-".len() + 4,
            "{s}"
        );
        assert!(
            s.rsplit('-')
                .next()
                .expect("hex")
                .chars()
                .all(|c| c.is_ascii_hexdigit())
        );
        assert!(check_id(&a).is_ok());
        assert!(check_id(&"a/b".parse().expect("slug")).is_err());
    }

    #[test]
    fn titles() {
        assert_eq!(title_of(&[]), "New chat");
        assert_eq!(
            title_of(&[
                msg(ChatRole::Assistant, "x", 1),
                msg(ChatRole::User, "  What is\nLTTB? ", 2)
            ]),
            "What is LTTB?"
        );
        let long = "ñ".repeat(80);
        let t = title_of(&[msg(ChatRole::User, &long, 1)]);
        assert_eq!(t.chars().count(), 60);
        assert!(t.ends_with('\u{2026}'));
    }

    #[test]
    fn gitignore_is_appended_once_and_keeps_lines() {
        let dir = tempfile::tempdir().expect("tmp");
        let p = dir.path().join(GITIGNORE_FILE);
        std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
        std::fs::write(&p, "cache/").expect("write");
        ensure_gitignore(dir.path()).expect("ensure");
        ensure_gitignore(dir.path()).expect("ensure twice");
        assert_eq!(
            std::fs::read_to_string(&p).expect("read"),
            "cache/\nagents/sessions/\n"
        );
        let fresh = tempfile::tempdir().expect("tmp");
        SessionStore::open(fresh.path()).expect("open");
        assert_eq!(
            std::fs::read_to_string(fresh.path().join(GITIGNORE_FILE)).expect("read"),
            "agents/sessions/\n"
        );
    }

    #[test]
    fn create_append_update_load_list() {
        let dir = tempfile::tempdir().expect("tmp");
        let st = SessionStore::open(dir.path()).expect("open");
        assert_eq!(st.workspace_root(), dir.path());
        let mut s = session("s-1-aaaa", 10);
        st.create(&s).expect("create");
        assert_eq!(st.create(&s), Err(SessionError::Exists("s-1-aaaa".into())));
        st.append(&s.id, &msg(ChatRole::User, "first question", 20))
            .expect("append");
        st.append(&s.id, &msg(ChatRole::Assistant, "answer", 30))
            .expect("append");
        s.usage.input = 99;
        st.update_session(&s).expect("update");
        let t = st.load(&s.id).expect("load");
        assert_eq!(t.session.usage.input, 99);
        assert_eq!(t.messages.len(), 2);
        let other = session("s-2-bbbb", 25);
        st.create(&other).expect("create");
        let list = st.list(|_| "anthropic".into()).expect("list");
        assert_eq!(
            list.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(),
            vec!["s-1-aaaa", "s-2-bbbb"]
        );
        assert_eq!(
            (list[0].title.as_str(), list[0].messages, list[0].updated),
            ("first question", 2, 30)
        );
        assert_eq!((list[1].title.as_str(), list[1].updated), ("New chat", 25));
        let missing: SessionId = "s-9-0000".parse().expect("id");
        assert_eq!(
            st.load(&missing),
            Err(SessionError::NotFound("s-9-0000".into()))
        );
        assert!(matches!(
            st.append(&missing, &msg(ChatRole::User, "x", 1)),
            Err(SessionError::NotFound(_))
        ));
        assert!(matches!(
            st.update_session(&session("s-9-0000", 1)),
            Err(SessionError::NotFound(_))
        ));

        let renamed = st.rename(&s.id, "  My custom   title ").expect("rename");
        assert_eq!(renamed.title.as_deref(), Some("My custom title"));
        assert_eq!(
            st.list(|_| "anthropic".into()).expect("list")[0].title,
            "My custom title"
        );
        let cleared = st.rename(&s.id, "   ").expect("clear");
        assert_eq!(cleared.title, None);
        assert_eq!(
            st.list(|_| "anthropic".into()).expect("list")[0].title,
            "first question"
        );
        assert!(st.delete(&other.id).expect("delete"));
        assert!(!st.delete(&other.id).expect("delete twice"));
        assert_eq!(st.list(|_| "anthropic".into()).expect("list").len(), 1);
    }

    #[test]
    fn partial_last_line_is_ignored_but_middle_corruption_is_reported() {
        let dir = tempfile::tempdir().expect("tmp");
        let st = SessionStore::open(dir.path()).expect("open");
        let s = session("s-3-cccc", 1);
        st.create(&s).expect("create");
        st.append(&s.id, &msg(ChatRole::User, "q", 2))
            .expect("append");
        let path = dir.path().join(SESSIONS_DIR).join("s-3-cccc.jsonl");
        let mut f = OpenOptions::new().append(true).open(&path).expect("open");
        f.write_all(b"{\"role\":\"assis").expect("write");
        drop(f);
        assert_eq!(st.load(&s.id).expect("load").messages.len(), 1);
        let header = serde_json::to_string(&s).expect("ser");
        let q = serde_json::to_string(&msg(ChatRole::User, "q", 2)).expect("ser");
        std::fs::write(&path, format!("{header}\nnot json\n{q}\n")).expect("write");
        assert!(matches!(st.load(&s.id), Err(SessionError::Corrupt(..))));
        std::fs::write(dir.path().join(SESSIONS_DIR).join("junk.jsonl"), "").expect("write");
        assert_eq!(st.list(|_| String::new()).expect("list").len(), 0);
    }
}
