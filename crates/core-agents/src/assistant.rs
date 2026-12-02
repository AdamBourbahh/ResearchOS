//! Workspace Assistant: the per-workspace history file and the prompts sent to the local CLI
//! agents in Verifier and Editor modes. Each workspace keeps its own history, so switching
//! subjects never mixes conversations; earlier turns of a mode are replayed in the prompt.

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::Path;

use core_domain::{AssistantMode, AssistantTurn, ChatRole};

/// Workspace-relative history file (one JSON turn per line).
pub const HISTORY_PATH: &str = ".researchos/agents/assistant.jsonl";
/// Turns kept when loading the history.
const HISTORY_KEEP: usize = 400;
/// Earlier turns of the same mode replayed in a prompt.
const PROMPT_TURNS: usize = 6;
/// Longest replayed turn.
const PROMPT_TURN_CHARS: usize = 4_000;

/// Folder of the text extracts agents should read instead of binary files.
pub const AGENT_CONTEXT_HINT: &str = ".researchos/agent_context";

pub fn load_history(root: &Path) -> std::io::Result<Vec<AssistantTurn>> {
    let text = match fs::read_to_string(root.join(HISTORY_PATH)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let turns: Vec<AssistantTurn> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let skip = turns.len().saturating_sub(HISTORY_KEEP);
    Ok(turns.into_iter().skip(skip).collect())
}

pub fn append(root: &Path, turn: &AssistantTurn) -> std::io::Result<()> {
    let path = root.join(HISTORY_PATH);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut line = serde_json::to_string(turn).map_err(std::io::Error::other)?;
    line.push('\n');
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

/// Forget the turns of `mode` (the other modes are kept).
pub fn clear(root: &Path, mode: AssistantMode) -> std::io::Result<()> {
    let path = root.join(HISTORY_PATH);
    let kept: String = load_history(root)?
        .into_iter()
        .filter(|t| t.mode != mode)
        .filter_map(|t| serde_json::to_string(&t).ok())
        .map(|l| l + "\n")
        .collect();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(kept.as_bytes())?;
        tmp.persist(&path).map_err(|e| e.error)?;
    }
    Ok(())
}

/// Everything a Verifier/Editor prompt is made of.
#[derive(Debug, Clone, Copy)]
pub struct PromptParts<'a> {
    pub mode: AssistantMode,
    pub question: &'a str,
    /// Workspace agent rules followed by the base instructions.
    pub instructions: &'a str,
    /// Pinned `<context>` blocks (may be empty).
    pub context: &'a str,
    /// Linked Gemini Notebook `(id, title)`.
    pub notebook: Option<(&'a str, Option<&'a str>)>,
    pub active_path: Option<&'a str>,
    pub history: &'a [AssistantTurn],
}

fn mode_rules(mode: AssistantMode) -> &'static str {
    match mode {
        AssistantMode::Verifier => {
            "MODE: VERIFIER (read-only). Do not create, edit, move or delete any file and do not \
run commands. Cross-check the user's notes, derivations and claims against the workspace \
material and the linked Gemini Notebook sources, and against external knowledge. Tag every \
claim [Source] when the workspace or notebook sources support it (name the file, page or \
cell) and [External Verification] when it rests on outside knowledge. State errors precisely \
and show the corrected step."
        }
        AssistantMode::Editor => {
            "MODE: EDITOR. You may create, modify or refactor .md, .tex, .ipynb, .csv and code files, \
strictly inside the current working directory (this workspace). Never write outside it or \
inside .researchos/ (you may read .researchos/agent_context/). Keep existing formatting and \
front matter. End with a short list of the files you changed."
        }
        AssistantMode::NotebookLm => {
            "MODE: NOTEBOOKLM. Answer only from the linked Gemini Notebook sources."
        }
    }
}

fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_owned(),
    }
}

/// The full prompt for a local agent run.
pub fn compose_prompt(p: &PromptParts<'_>) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}\n\n{}\n", p.instructions.trim(), mode_rules(p.mode));
    let _ = writeln!(
        out,
        "The current directory is the workspace. Text extracts of its PDFs (--- PAGE N ---), \
notebooks (--- CELL N ---) and tables are in {AGENT_CONTEXT_HINT}/<file path>.md (index: \
{AGENT_CONTEXT_HINT}/manifest.json); read those instead of binary files."
    );
    if let Some((id, title)) = p.notebook {
        let _ = writeln!(
            out,
            "This workspace is linked to the Gemini Notebook {:?} (notebook id {id}). When the \
`notebooklm` MCP tools are available, query that notebook id to check claims against its \
sources.",
            title.unwrap_or("untitled")
        );
    }
    if let Some(path) = p.active_path {
        let _ = writeln!(out, "The user is looking at the file `{path}`.");
    }
    if !p.context.trim().is_empty() {
        let _ = writeln!(out, "\nPinned material:\n{}", p.context.trim());
    }
    let earlier: Vec<&AssistantTurn> = p
        .history
        .iter()
        .filter(|t| t.mode == p.mode && !t.text.trim().is_empty())
        .collect();
    let earlier = &earlier[earlier.len().saturating_sub(PROMPT_TURNS)..];
    if !earlier.is_empty() {
        out.push_str("\nEarlier in this conversation:\n");
        for t in earlier {
            let who = match t.role {
                ChatRole::User => "User",
                ChatRole::Assistant => "Assistant",
            };
            let _ = writeln!(out, "{who}: {}", clip(t.text.trim(), PROMPT_TURN_CHARS));
        }
    }
    let _ = write!(out, "\nUser request:\n{}", p.question.trim());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(mode: AssistantMode, role: ChatRole, text: &str, at: i64) -> AssistantTurn {
        AssistantTurn {
            mode,
            role,
            text: text.into(),
            at,
            citations: Vec::new(),
            agent: None,
            failed: false,
        }
    }

    #[test]
    fn history_appends_loads_and_clears_per_mode() {
        let dir = tempfile::tempdir().expect("tmp");
        assert!(load_history(dir.path()).expect("empty").is_empty());
        append(
            dir.path(),
            &turn(AssistantMode::Verifier, ChatRole::User, "check", 1),
        )
        .expect("a");
        append(
            dir.path(),
            &turn(AssistantMode::Editor, ChatRole::User, "write", 2),
        )
        .expect("a");
        fs::OpenOptions::new()
            .append(true)
            .open(dir.path().join(HISTORY_PATH))
            .expect("open")
            .write_all(b"not json\n")
            .expect("garbage");
        assert_eq!(load_history(dir.path()).expect("load").len(), 2);
        clear(dir.path(), AssistantMode::Verifier).expect("clear");
        let left = load_history(dir.path()).expect("load");
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].mode, AssistantMode::Editor);
    }

    #[test]
    fn prompts_carry_mode_rules_notebook_context_and_history() {
        let history = [
            turn(
                AssistantMode::Verifier,
                ChatRole::User,
                "Is eq. 3 right?",
                1,
            ),
            turn(
                AssistantMode::Verifier,
                ChatRole::Assistant,
                "No [Source]",
                2,
            ),
            turn(
                AssistantMode::Editor,
                ChatRole::User,
                "unrelated editor turn",
                3,
            ),
        ];
        let prompt = compose_prompt(&PromptParts {
            mode: AssistantMode::Verifier,
            question: " And eq. 4? ",
            instructions: "Be terse.",
            context: "<context id=\"notes/a\" kind=\"note\">x</context>",
            notebook: Some(("nb-1", Some("Physics"))),
            active_path: Some("notes/waves.md"),
            history: &history,
        });
        assert!(prompt.starts_with("Be terse.\n\nMODE: VERIFIER (read-only)."));
        assert!(prompt.contains("[External Verification]"));
        assert!(prompt.contains("notebook id nb-1"));
        assert!(prompt.contains(".researchos/agent_context/<file path>.md"));
        assert!(prompt.contains("`notes/waves.md`"));
        assert!(prompt.contains("Pinned material:\n<context id=\"notes/a\""));
        assert!(prompt.contains("User: Is eq. 3 right?\nAssistant: No [Source]"));
        assert!(!prompt.contains("unrelated editor turn"));
        assert!(prompt.ends_with("User request:\nAnd eq. 4?"));

        let editor = compose_prompt(&PromptParts {
            mode: AssistantMode::Editor,
            question: "Fix it",
            instructions: "",
            context: "",
            notebook: None,
            active_path: None,
            history: &[],
        });
        assert!(editor.contains("MODE: EDITOR"));
        assert!(!editor.contains("Gemini Notebook"));
        assert!(!editor.contains("Pinned material"));
    }
}
