//! Workspaces: a typed local folder with `.researchos/workspace.toml`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use ts_rs::TS;

use crate::{DomainError, UnixMillis, WorkspaceId};

/// Path of the config file relative to the workspace root.
pub const WORKSPACE_CONFIG_PATH: &str = ".researchos/workspace.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum WorkspaceKind {
    Research,
    Project,
    Course,
    #[default]
    General,
}

impl WorkspaceKind {
    pub const ALL: [Self; 4] = [Self::Research, Self::Project, Self::Course, Self::General];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Research => "research",
            Self::Project => "project",
            Self::Course => "course",
            Self::General => "general",
        }
    }
}

impl fmt::Display for WorkspaceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WorkspaceKind {
    type Err = DomainError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str().eq_ignore_ascii_case(s.trim()))
            .ok_or_else(|| DomainError::UnknownVariant {
                kind: "workspace kind",
                value: s.to_owned(),
            })
    }
}

/// Workspace-scoped rules handed to agents.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AgentRules {
    /// Extra system prompt prepended to every agent session in this workspace.
    pub system_prompt: Option<String>,
    /// MCP tools that may write (append hypothesis, edit notes). Read tools are always on.
    pub allow_write_tools: bool,
    /// Globs (workspace-relative) agents must never read.
    pub deny_paths: Vec<String>,
}

/// Contents of `.researchos/workspace.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkspaceConfig {
    /// Config format version (currently 1).
    #[serde(default = "WorkspaceConfig::current_version")]
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub kind: WorkspaceKind,
    /// Subject of the shared catalog this workspace belongs to (one workspace per subject).
    #[serde(default)]
    pub subject: Option<String>,
    /// Linked Git repository (path or remote URL) used for commit pinning.
    #[serde(default)]
    pub git_repo: Option<String>,
    #[serde(default)]
    pub agent_rules: AgentRules,
    /// Env vars injected into CLI agent bridges and experiment watchers.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

impl WorkspaceConfig {
    pub const CURRENT_VERSION: u32 = 1;

    fn current_version() -> u32 {
        Self::CURRENT_VERSION
    }

    pub fn new(name: impl Into<String>, kind: WorkspaceKind) -> Self {
        Self {
            version: Self::CURRENT_VERSION,
            name: name.into(),
            kind,
            subject: None,
            git_repo: None,
            agent_rules: AgentRules::default(),
            env: BTreeMap::new(),
        }
    }
}

/// An opened workspace as seen by the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Workspace {
    pub id: WorkspaceId,
    /// Absolute path of the workspace folder.
    pub root: String,
    pub config: WorkspaceConfig,
    #[ts(type = "number")]
    pub last_opened: UnixMillis,
}

/// Entry of the per-install registry of known workspaces (recent list / switcher).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkspaceSummary {
    pub id: WorkspaceId,
    pub name: String,
    pub kind: WorkspaceKind,
    /// Subject this workspace belongs to, if any.
    #[serde(default)]
    pub subject: Option<String>,
    /// Absolute path of the workspace folder.
    pub root: String,
    #[ts(type = "number")]
    pub last_opened: UnixMillis,
    /// False when the folder or its `workspace.toml` no longer exists.
    #[serde(default = "default_true")]
    pub available: bool,
}

fn default_true() -> bool {
    true
}

impl From<&Workspace> for WorkspaceSummary {
    fn from(w: &Workspace) -> Self {
        Self {
            id: w.id.clone(),
            name: w.config.name.clone(),
            kind: w.config.kind,
            subject: w.config.subject.clone(),
            root: w.root.clone(),
            last_opened: w.last_opened,
            available: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_parses_case_insensitively() {
        assert_eq!(
            "Research".parse::<WorkspaceKind>(),
            Ok(WorkspaceKind::Research)
        );
        assert_eq!(
            " course ".parse::<WorkspaceKind>(),
            Ok(WorkspaceKind::Course)
        );
        assert!("lab".parse::<WorkspaceKind>().is_err());
        for k in WorkspaceKind::ALL {
            assert_eq!(k.to_string().parse::<WorkspaceKind>(), Ok(k));
        }
    }

    #[test]
    fn minimal_toml_fills_defaults() {
        let cfg: WorkspaceConfig = toml::from_str(r#"name = "Thesis""#).expect("toml");
        assert_eq!(cfg, WorkspaceConfig::new("Thesis", WorkspaceKind::General));
    }

    #[test]
    fn full_toml_round_trip() {
        let src = r#"
version = 1
name = "ViT ablations"
kind = "research"
gitRepo = "../vit-code"
subject = "Computer vision"

[agentRules]
systemPrompt = "Cite every claim."
allowWriteTools = true
denyPaths = ["private/**"]

[env]
CUDA_VISIBLE_DEVICES = "0"
"#;
        let cfg: WorkspaceConfig = toml::from_str(src).expect("toml");
        assert_eq!(cfg.kind, WorkspaceKind::Research);
        assert_eq!(cfg.subject.as_deref(), Some("Computer vision"));
        assert!(cfg.agent_rules.allow_write_tools);
        assert_eq!(cfg.env["CUDA_VISIBLE_DEVICES"], "0");
        let again: WorkspaceConfig =
            toml::from_str(&toml::to_string(&cfg).expect("ser")).expect("de");
        assert_eq!(again, cfg);
    }
}
