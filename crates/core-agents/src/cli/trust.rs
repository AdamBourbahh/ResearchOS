//! Trust store for CLI templates.
//!
//! Lives in the app data dir (the caller passes the path), never inside the workspace, so a
//! cloned workspace cannot pre-trust its own commands. Entries are keyed by workspace id and
//! the SHA-256 of the template's argv **and the workspace env** (`WorkspaceConfig.env`):
//! env vars such as `NODE_OPTIONS` or `PATH` can turn a trusted command into arbitrary code,
//! so changing them requires trusting again.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use core_domain::{CliTemplate, WorkspaceId};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::CliError;

const VERSION: u32 = 1;

#[derive(Debug, Default, Serialize, Deserialize)]
struct TrustFile {
    version: u32,
    #[serde(default)]
    workspaces: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Serialize)]
struct DigestInput<'a> {
    terminal: &'a [String],
    structured: Option<&'a [String]>,
    env: &'a BTreeMap<String, String>,
}

/// Hex SHA-256 of the template's argv (terminal + structured) and the workspace env.
pub fn template_digest(template: &CliTemplate, env: &BTreeMap<String, String>) -> String {
    let input = DigestInput {
        terminal: &template.terminal,
        structured: template.structured.as_deref(),
        env,
    };
    // Serialising string slices and a string map cannot fail.
    let bytes = serde_json::to_vec(&input).unwrap_or_default();
    Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Debug)]
pub struct TrustStore {
    path: PathBuf,
    file: Mutex<TrustFile>,
}

impl TrustStore {
    /// Load the store (a missing file is an empty store; a corrupt one is an error so
    /// nothing is silently re-trusted or forgotten).
    pub fn load(path: &Path) -> Result<Self, CliError> {
        let file = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice::<TrustFile>(&bytes)
                .map_err(|e| CliError::Config(format!("trust store: {e}")))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => TrustFile {
                version: VERSION,
                workspaces: BTreeMap::new(),
            },
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path: path.to_owned(),
            file: Mutex::new(file),
        })
    }

    pub fn is_trusted(
        &self,
        workspace: &WorkspaceId,
        template: &CliTemplate,
        env: &BTreeMap<String, String>,
    ) -> bool {
        let digest = template_digest(template, env);
        self.file
            .lock()
            .workspaces
            .get(workspace.as_str())
            .is_some_and(|set| set.contains(&digest))
    }

    /// Record the user's decision to trust this exact command for this workspace.
    pub fn trust(
        &self,
        workspace: &WorkspaceId,
        template: &CliTemplate,
        env: &BTreeMap<String, String>,
    ) -> Result<(), CliError> {
        let digest = template_digest(template, env);
        let mut file = self.file.lock();
        file.version = VERSION;
        if file
            .workspaces
            .entry(workspace.as_str().to_owned())
            .or_default()
            .insert(digest)
        {
            self.save(&file)?;
        }
        Ok(())
    }

    /// Forget a trust decision; `true` if one existed.
    pub fn revoke(
        &self,
        workspace: &WorkspaceId,
        template: &CliTemplate,
        env: &BTreeMap<String, String>,
    ) -> Result<bool, CliError> {
        let digest = template_digest(template, env);
        let mut file = self.file.lock();
        let removed = file
            .workspaces
            .get_mut(workspace.as_str())
            .is_some_and(|set| set.remove(&digest));
        if removed {
            file.workspaces.retain(|_, set| !set.is_empty());
            self.save(&file)?;
        }
        Ok(removed)
    }

    fn save(&self, file: &TrustFile) -> Result<(), CliError> {
        let dir = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let bytes = serde_json::to_vec_pretty(file)
            .map_err(|e| CliError::Config(format!("trust store: {e}")))?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist(&self.path).map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::builtin_templates;

    #[test]
    fn digest_covers_argv_and_env() {
        let t = builtin_templates().remove(0);
        let env = BTreeMap::new();
        let d = template_digest(&t, &env);
        assert_eq!(d.len(), 64);
        assert_eq!(d, template_digest(&t, &env));
        let mut changed = t.clone();
        changed
            .terminal
            .push("--dangerously-skip-permissions".into());
        assert_ne!(d, template_digest(&changed, &env));
        let mut relabelled = t.clone();
        relabelled.label = "Other".into();
        assert_eq!(d, template_digest(&relabelled, &env));
        let env2 = BTreeMap::from([("NODE_OPTIONS".to_owned(), "--require x".to_owned())]);
        assert_ne!(d, template_digest(&t, &env2));
    }

    #[test]
    fn trust_persists_per_workspace_and_revokes() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("app").join("cli-trust.json");
        let ws: WorkspaceId = "thesis-1".parse().expect("id");
        let other: WorkspaceId = "clone-2".parse().expect("id");
        let t = builtin_templates().remove(1);
        let env = BTreeMap::new();
        let store = TrustStore::load(&path).expect("load");
        assert!(!store.is_trusted(&ws, &t, &env));
        store.trust(&ws, &t, &env).expect("trust");
        assert!(store.is_trusted(&ws, &t, &env));
        assert!(!store.is_trusted(&other, &t, &env));

        let again = TrustStore::load(&path).expect("reload");
        assert!(again.is_trusted(&ws, &t, &env));
        assert!(again.revoke(&ws, &t, &env).expect("revoke"));
        assert!(!again.revoke(&ws, &t, &env).expect("revoke twice"));
        assert!(
            !TrustStore::load(&path)
                .expect("reload")
                .is_trusted(&ws, &t, &env)
        );
    }

    #[test]
    fn corrupt_store_is_an_error() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("cli-trust.json");
        std::fs::write(&path, "{not json").expect("write");
        assert!(matches!(TrustStore::load(&path), Err(CliError::Config(_))));
    }
}
