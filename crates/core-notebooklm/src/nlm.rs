//! Typed wrapper over the `nlm` CLI (notebooklm-mcp-cli). Every call uses the CLI's own
//! `--json` output; the shapes are pinned by the fixtures captured from nlm 0.16.10.

use std::path::Path;

use core_domain::{
    NlmAnswer, NlmCitation, NlmHealth, NlmNotebook, NlmQuery, NlmSource, NlmUsage, NlmUsageWindow,
    StudioArtifact, StudioKind,
};
use serde::Deserialize;
use serde_json::Value;

use crate::runner::{RunOutput, Runner};

#[derive(Debug, thiserror::Error)]
pub enum NlmError {
    #[error("the nlm CLI is not installed")]
    NotInstalled,
    /// The saved Google login is missing or expired; `nlm login` renews it.
    #[error("Gemini Notebook login expired: {0}")]
    AuthExpired(String),
    #[error("nlm failed: {0}")]
    Failed(String),
    #[error("unexpected nlm output: {0}")]
    Parse(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, NlmError>;

impl From<NlmError> for core_domain::IpcError {
    fn from(e: NlmError) -> Self {
        use core_domain::IpcErrorCode as C;
        let code = match &e {
            NlmError::NotInstalled => C::NotFound,
            NlmError::AuthExpired(_) => C::AuthExpired,
            NlmError::Failed(_) => C::Network,
            NlmError::Parse(_) => C::Parse,
            NlmError::Io(_) => C::Io,
        };
        Self::new(code, e.to_string())
    }
}

/// Phrases nlm prints when its saved cookies no longer work.
const AUTH_MARKERS: [&str; 7] = [
    "cookies have expired",
    "authentication may have expired",
    "authentication expired",
    "not authenticated",
    "no saved credentials",
    "please run nlm login",
    "run `nlm login`",
];

fn is_auth_failure(text: &str) -> bool {
    let lower = text.to_lowercase();
    AUTH_MARKERS.iter().any(|m| lower.contains(m))
}

/// The error message of a failed run: the `error` field of nlm's JSON error object when
/// there is one, else stderr, else stdout.
fn failure_message(out: &RunOutput) -> String {
    serde_json::from_str::<Value>(out.stdout.trim())
        .ok()
        .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
        .or_else(|| {
            let err = out.stderr.trim();
            (!err.is_empty()).then(|| err.to_owned())
        })
        .unwrap_or_else(|| out.stdout.trim().to_owned())
        .chars()
        .take(2_000)
        .collect()
}

fn parse<T: for<'de> Deserialize<'de>>(stdout: &str) -> Result<T> {
    serde_json::from_str(stdout.trim()).map_err(|e| NlmError::Parse(e.to_string()))
}

fn s(v: &str) -> String {
    v.to_owned()
}

#[derive(Deserialize)]
struct RawNotebook {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    source_count: u32,
    #[serde(default)]
    updated_at: Option<String>,
}

#[derive(Deserialize)]
struct RawCreated {
    notebook_id: String,
    #[serde(default)]
    title: String,
}

#[derive(Deserialize)]
struct RawSource {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default, rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct RawAdded {
    source_id: String,
}

#[derive(Deserialize)]
struct RawReference {
    source_id: String,
    citation_number: u32,
    #[serde(default)]
    cited_text: Option<String>,
}

#[derive(Deserialize)]
struct RawAnswer {
    answer: String,
    #[serde(default)]
    conversation_id: Option<String>,
    #[serde(default)]
    citations: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    references: Vec<RawReference>,
}

#[derive(Deserialize)]
struct RawWindow {
    window: String,
    #[serde(default)]
    percent_used: f64,
    #[serde(default)]
    percent_remaining: f64,
    #[serde(default)]
    resets_at: Option<String>,
}

#[derive(Deserialize)]
struct RawUsage {
    #[serde(default)]
    windows: Vec<RawWindow>,
    #[serde(default)]
    tier: Option<String>,
}

#[derive(Deserialize)]
struct RawArtifact {
    id: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    status: String,
}

#[derive(Deserialize)]
struct RawStarted {
    artifact_id: String,
    #[serde(default)]
    artifact_type: String,
    #[serde(default)]
    status: String,
}

/// The `nlm` CLI behind a [`Runner`].
#[derive(Debug)]
pub struct Nlm<R: Runner> {
    runner: R,
}

impl<R: Runner> Nlm<R> {
    pub fn new(runner: R) -> Self {
        Self { runner }
    }

    pub fn runner(&self) -> &R {
        &self.runner
    }

    /// Run and fail on a non-zero exit, classifying expired logins.
    fn call(&self, args: &[String]) -> Result<String> {
        let out = self.runner.run(args)?;
        if out.success {
            return Ok(out.stdout);
        }
        let message = failure_message(&out);
        if is_auth_failure(&message) || is_auth_failure(&out.stderr) {
            Err(NlmError::AuthExpired(message))
        } else {
            Err(NlmError::Failed(message))
        }
    }

    /// Credentials check (a real API call) plus plan usage.
    pub fn health(&self) -> Result<NlmHealth> {
        let out = self.runner.run(&[s("login"), s("--check")])?;
        let text = format!("{}\n{}", out.stdout, out.stderr);
        if !out.success {
            let message = failure_message(&out);
            let lower = text.to_lowercase();
            // A failed credentials check that talks about logins or credentials means the
            // saved login is unusable; anything else (network, crash) is a plain failure.
            return if is_auth_failure(&text)
                || lower.contains("login")
                || lower.contains("credential")
                || lower.contains("expired")
            {
                Ok(NlmHealth::AuthExpired { message })
            } else {
                Err(NlmError::Failed(message))
            };
        }
        let field = |name: &str| {
            text.lines().find_map(|l| {
                l.trim()
                    .strip_prefix(name)
                    .map(|v| v.trim().to_owned())
                    .filter(|v| !v.is_empty())
            })
        };
        let usage = self.usage().ok();
        Ok(NlmHealth::Authenticated {
            profile: field("Profile:"),
            account: field("Account:"),
            usage,
        })
    }

    pub fn usage(&self) -> Result<NlmUsage> {
        let raw: RawUsage = parse(&self.call(&[s("usage"), s("--json")])?)?;
        Ok(NlmUsage {
            windows: raw
                .windows
                .into_iter()
                .map(|w| NlmUsageWindow {
                    window: w.window,
                    percent_used: w.percent_used,
                    percent_remaining: w.percent_remaining,
                    resets_at: w.resets_at,
                })
                .collect(),
            tier: raw.tier,
        })
    }

    /// `nlm login`: opens the user's browser to renew the saved Google login.
    pub fn login(&self) -> Result<()> {
        self.call(&[s("login")]).map(drop)
    }

    pub fn notebooks(&self) -> Result<Vec<NlmNotebook>> {
        let raw: Vec<RawNotebook> = parse(&self.call(&[s("notebook"), s("list"), s("--json")])?)?;
        Ok(raw
            .into_iter()
            .map(|n| NlmNotebook {
                id: n.id,
                title: n.title,
                source_count: n.source_count,
                updated_at: n.updated_at,
            })
            .collect())
    }

    pub fn create_notebook(&self, title: &str) -> Result<NlmNotebook> {
        let raw: RawCreated =
            parse(&self.call(&[s("notebook"), s("create"), s(title), s("--json")])?)?;
        Ok(NlmNotebook {
            id: raw.notebook_id,
            title: if raw.title.is_empty() {
                title.to_owned()
            } else {
                raw.title
            },
            source_count: 0,
            updated_at: None,
        })
    }

    pub fn sources(&self, notebook: &str) -> Result<Vec<NlmSource>> {
        let raw: Vec<RawSource> =
            parse(&self.call(&[s("source"), s("list"), s(notebook), s("--json")])?)?;
        Ok(raw
            .into_iter()
            .map(|r| NlmSource {
                id: r.id,
                title: r.title,
                kind: r.kind,
                path: None,
            })
            .collect())
    }

    /// Upload a local file and wait until NotebookLM has processed it; returns the source id.
    pub fn add_file(&self, notebook: &str, file: &Path) -> Result<String> {
        let raw: RawAdded = parse(&self.call(&[
            s("source"),
            s("add"),
            s(notebook),
            s("--file"),
            file.to_string_lossy().into_owned(),
            s("--wait"),
            s("--json"),
        ])?)?;
        Ok(raw.source_id)
    }

    pub fn delete_source(&self, source: &str) -> Result<()> {
        self.call(&[
            s("source"),
            s("delete"),
            s(source),
            s("--confirm"),
            s("--json"),
        ])
        .map(drop)
    }

    /// Grounded answer from the notebook's sources (no local agent tokens involved).
    pub fn query(&self, notebook: &str, q: &NlmQuery) -> Result<NlmAnswer> {
        let mut args = vec![
            s("notebook"),
            s("query"),
            s(notebook),
            q.prompt.clone(),
            s("--json"),
        ];
        if !q.source_ids.is_empty() {
            args.extend([s("--source-ids"), q.source_ids.join(",")]);
        }
        if let Some(cid) = q.conversation_id.as_deref().filter(|c| !c.is_empty()) {
            args.extend([s("--conversation-id"), s(cid)]);
        }
        let raw: RawAnswer = parse(&self.call(&args)?)?;
        let mut citations: Vec<NlmCitation> = Vec::new();
        for r in raw.references {
            if !citations.iter().any(|c| c.number == r.citation_number) {
                citations.push(NlmCitation {
                    number: r.citation_number,
                    source_id: r.source_id,
                    cited_text: r.cited_text,
                    path: None,
                });
            }
        }
        for (number, source_id) in raw.citations {
            let Ok(number) = number.parse::<u32>() else {
                continue;
            };
            if !citations.iter().any(|c| c.number == number) {
                citations.push(NlmCitation {
                    number,
                    source_id,
                    cited_text: None,
                    path: None,
                });
            }
        }
        citations.sort_by_key(|c| c.number);
        Ok(NlmAnswer {
            answer: raw.answer,
            conversation_id: raw.conversation_id,
            citations,
        })
    }

    /// Start generating a Studio artifact (it completes in the background).
    pub fn studio_create(
        &self,
        notebook: &str,
        kind: StudioKind,
        source_ids: &[String],
    ) -> Result<StudioArtifact> {
        let mut args = match kind {
            StudioKind::Audio => vec![s("audio"), s("create"), s(notebook)],
            StudioKind::Report => vec![
                s("report"),
                s("create"),
                s(notebook),
                s("--format"),
                s("Study Guide"),
            ],
            StudioKind::Flashcards => vec![s("flashcards"), s("create"), s(notebook)],
            StudioKind::Quiz => vec![s("quiz"), s("create"), s(notebook)],
            StudioKind::MindMap => vec![s("mindmap"), s("create"), s(notebook)],
        };
        if !source_ids.is_empty() {
            args.extend([s("--source-ids"), source_ids.join(",")]);
        }
        args.extend([s("--confirm"), s("--json")]);
        let raw: RawStarted = parse(&self.call(&args)?)?;
        Ok(StudioArtifact {
            id: raw.artifact_id,
            kind: if raw.artifact_type.is_empty() {
                kind.remote_type().to_owned()
            } else {
                raw.artifact_type
            },
            status: raw.status,
        })
    }

    pub fn studio_status(&self, notebook: &str) -> Result<Vec<StudioArtifact>> {
        let raw: Vec<RawArtifact> =
            parse(&self.call(&[s("studio"), s("status"), s(notebook), s("--json")])?)?;
        Ok(raw
            .into_iter()
            .map(|a| StudioArtifact {
                id: a.id,
                kind: a.kind,
                status: a.status,
            })
            .collect())
    }

    /// Download a completed artifact to `dest` (Markdown for quizzes and flashcards).
    pub fn download(
        &self,
        notebook: &str,
        kind: StudioKind,
        artifact: &str,
        dest: &Path,
    ) -> Result<()> {
        let noun = match kind {
            StudioKind::Audio => "audio",
            StudioKind::Report => "report",
            StudioKind::Flashcards => "flashcards",
            StudioKind::Quiz => "quiz",
            StudioKind::MindMap => "mind-map",
        };
        let mut args = vec![
            s("download"),
            s(noun),
            s(notebook),
            s("--id"),
            s(artifact),
            s("--output"),
            dest.to_string_lossy().into_owned(),
        ];
        if matches!(kind, StudioKind::Flashcards | StudioKind::Quiz) {
            args.extend([s("--format"), s("markdown")]);
        }
        self.call(&args).map(drop)
    }
}

/// File extension of a downloaded artifact of `kind`.
pub fn artifact_extension(kind: StudioKind) -> &'static str {
    match kind {
        StudioKind::Audio => "m4a",
        StudioKind::Report | StudioKind::Flashcards | StudioKind::Quiz => "md",
        StudioKind::MindMap => "json",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::fake::FakeRunner;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures")
                .join(name),
        )
        .expect("fixture")
    }

    /// Against the real `nlm` on PATH: `cargo test -p core-notebooklm -- --ignored`.
    #[test]
    #[ignore = "needs the nlm CLI and a Google login"]
    fn live_health_and_notebooks() {
        let runner = crate::ProcessRunner::new("nlm".into(), crate::Children::default());
        let nlm = Nlm::new(runner);
        let health = nlm.health().expect("health");
        assert!(
            matches!(health, NlmHealth::Authenticated { .. }),
            "{health:?}"
        );
        nlm.notebooks().expect("notebooks");
    }

    #[test]
    fn health_reads_the_login_check_and_usage() {
        let runner = FakeRunner::default()
            .ok(&fixture("login_check.txt"))
            .ok(&fixture("usage.json"));
        let health = Nlm::new(runner).health().expect("health");
        let NlmHealth::Authenticated {
            profile,
            account,
            usage,
        } = health
        else {
            panic!("authenticated expected: {health:?}");
        };
        assert_eq!(profile.as_deref(), Some("default"));
        assert_eq!(account.as_deref(), Some("student@example.com"));
        let usage = usage.expect("usage");
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].window, "rolling");
        assert_eq!(
            usage.tier.as_deref(),
            Some("NOTEBOOKLM_TIER_PRO_CONSUMER_USER")
        );
    }

    #[test]
    fn expired_cookies_are_reported_as_such() {
        let runner = FakeRunner::default().fail(
            "",
            "Error: Cookies have expired. Run `nlm login` to re-authenticate.",
        );
        assert!(matches!(
            Nlm::new(runner).health().expect("health"),
            NlmHealth::AuthExpired { .. }
        ));
        let runner = FakeRunner::default().fail("", "Error: authentication may have expired");
        assert!(matches!(
            Nlm::new(runner).notebooks(),
            Err(NlmError::AuthExpired(_))
        ));
    }

    #[test]
    fn json_errors_carry_their_message() {
        let runner = FakeRunner::default().fail(&fixture("query_err.json"), "");
        let err = Nlm::new(runner)
            .query(
                "nb",
                &NlmQuery {
                    prompt: "x".into(),
                    source_ids: vec![],
                    conversation_id: None,
                },
            )
            .expect_err("error");
        assert_eq!(
            err.to_string(),
            "nlm failed: Query failed: API error (code 5): NOT_FOUND"
        );
    }

    #[test]
    fn notebooks_sources_and_creation_parse() {
        let runner = FakeRunner::default()
            .ok(&fixture("notebook_list.json"))
            .ok(&fixture("create.json"))
            .ok(&fixture("sources.json"))
            .ok(&fixture("add_file.json"))
            .ok(&fixture("source_delete.json"));
        let nlm = Nlm::new(runner);
        let list = nlm.notebooks().expect("list");
        assert_eq!(list[0].id, "6beb8696-85c8-462a-ac5c-53b6eb1f6b46");
        let created = nlm.create_notebook("Physics").expect("create");
        assert_eq!(created.id, "f7ae7ef2-b4dc-4337-b3a2-afbab19c5766");
        assert_eq!(created.title, "ALL-IN-ONE fixture (temporary)");
        let sources = nlm.sources(&created.id).expect("sources");
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[1].title, "waves.md");
        assert_eq!(sources[1].kind, "generated_text");
        let id = nlm
            .add_file(&created.id, Path::new("waves.md"))
            .expect("add");
        assert_eq!(id, "2cab3ac7-b8b9-48c4-9f4d-cf9539116822");
        nlm.delete_source(&id).expect("delete");
        let calls = nlm.runner.calls.lock();
        assert_eq!(
            calls[3],
            [
                "source",
                "add",
                "f7ae7ef2-b4dc-4337-b3a2-afbab19c5766",
                "--file",
                "waves.md",
                "--wait",
                "--json"
            ]
        );
    }

    #[test]
    fn query_maps_references_to_citations_and_passes_options() {
        let runner = FakeRunner::default().ok(&fixture("query.json"));
        let nlm = Nlm::new(runner);
        let answer = nlm
            .query(
                "nb",
                &NlmQuery {
                    prompt: "Speed of sound?".into(),
                    source_ids: vec!["a".into(), "b".into()],
                    conversation_id: Some("c1".into()),
                },
            )
            .expect("query");
        assert!(answer.answer.contains("343 m/s"));
        assert_eq!(
            answer.conversation_id.as_deref(),
            Some("f360db6e-5e8f-4e4c-963b-b7ce0ec3dcd6")
        );
        assert_eq!(answer.citations.len(), 1);
        assert_eq!(answer.citations[0].number, 1);
        assert!(
            answer.citations[0]
                .cited_text
                .as_deref()
                .is_some_and(|t| t.contains("wave equation"))
        );
        let calls = nlm.runner.calls.lock();
        assert_eq!(
            calls[0],
            [
                "notebook",
                "query",
                "nb",
                "Speed of sound?",
                "--json",
                "--source-ids",
                "a,b",
                "--conversation-id",
                "c1"
            ]
        );
    }

    #[test]
    fn studio_create_status_and_download() {
        let runner = FakeRunner::default()
            .ok(&fixture("studio_create.json"))
            .ok(&fixture("studio_status.json"))
            .ok("✓ Downloaded report to: report.md");
        let nlm = Nlm::new(runner);
        let started = nlm
            .studio_create("nb", StudioKind::Report, &[])
            .expect("create");
        assert_eq!(started.id, "6d42fe06-84ef-444d-aee9-10e114ebf56a");
        assert_eq!(started.status, "unknown");
        let status = nlm.studio_status("nb").expect("status");
        assert_eq!(status[0].status, "completed");
        assert_eq!(status[0].kind, "report");
        nlm.download(
            "nb",
            StudioKind::Report,
            &started.id,
            Path::new("a/report.md"),
        )
        .expect("download");
        let calls = nlm.runner.calls.lock();
        assert_eq!(
            calls[0],
            [
                "report",
                "create",
                "nb",
                "--format",
                "Study Guide",
                "--confirm",
                "--json"
            ]
        );
        assert_eq!(calls[2][..2], ["download", "report"]);
    }
}
