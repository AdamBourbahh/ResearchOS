//! Per-install registry of known workspaces (recent list / switcher).

use std::fs;
use std::path::{Path, PathBuf};

use core_domain::{WORKSPACE_CONFIG_PATH, Workspace, WorkspaceId, WorkspaceSummary};
use serde::{Deserialize, Serialize};

use crate::Result;

#[derive(Serialize, Deserialize, Default)]
struct RegistryFile {
    #[serde(default)]
    workspaces: Vec<WorkspaceSummary>,
}

#[derive(Debug)]
pub struct Registry {
    path: PathBuf,
    entries: Vec<WorkspaceSummary>,
}

impl Registry {
    /// Load the registry. A missing or corrupt file yields an empty registry.
    pub fn load(path: &Path) -> Result<Self> {
        let entries = fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<RegistryFile>(&t).ok())
            .map(|f| f.workspaces)
            .unwrap_or_default();
        Ok(Self {
            path: path.to_path_buf(),
            entries,
        })
    }

    /// Known workspaces, most recently opened first; `available` reflects the disk now.
    pub fn list(&self) -> Vec<WorkspaceSummary> {
        let temp = crate::workspace::canonical_path(&std::env::temp_dir());
        let mut out: Vec<WorkspaceSummary> = self
            .entries
            .iter()
            .filter(|entry| !is_legacy_fixture(Path::new(&entry.root), &temp))
            .cloned()
            .map(|mut e| {
                e.available = Path::new(&e.root).join(WORKSPACE_CONFIG_PATH).is_file();
                e
            })
            .collect();
        out.sort_by(|a, b| {
            b.last_opened
                .cmp(&a.last_opened)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    /// Insert or update the entry for `ws` and persist atomically.
    pub fn touch(&mut self, ws: &Workspace) -> Result<()> {
        let summary = WorkspaceSummary::from(ws);
        match self.entries.iter_mut().find(|e| e.id == ws.id) {
            Some(existing) => *existing = summary,
            None => self.entries.push(summary),
        }
        self.save()
    }

    /// Forget a workspace (files on disk are untouched). Returns whether it was present.
    pub fn remove(&mut self, id: &WorkspaceId) -> Result<bool> {
        let before = self.entries.len();
        self.entries.retain(|e| &e.id != id);
        let removed = self.entries.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&RegistryFile {
            workspaces: self.entries.clone(),
        })?;
        let mut tmp = self.path.clone().into_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

// Older desktop smoke runs wrote workspaces to the normal app registry.
// Hide only their known paths under the OS temp directory.
fn is_legacy_fixture(root: &Path, temp: &Path) -> bool {
    let Ok(relative) = root.strip_prefix(temp) else {
        return false;
    };
    let mut parts = relative.iter();
    let (Some(folder), Some(workspace), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let Some(folder) = folder.to_str() else {
        return false;
    };
    if folder == "ros-e2e" {
        return workspace == "kb-ws";
    }
    let Some((prefix, suffix)) = folder.rsplit_once('-') else {
        return false;
    };
    if suffix.len() != 32 || !suffix.bytes().all(|c| c.is_ascii_hexdigit()) {
        return false;
    }
    match prefix {
        "ros-e2e" => workspace == "kb-ws",
        "ros-literature-e2e" => workspace == "workspace" || workspace == "other-workspace",
        "ros-study-e2e" | "ros-agents-e2e" | "ros-lab-e2e" | "ros-p4-kb" | "ros-p6-kb" => {
            workspace == "workspace"
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::create_workspace;
    use core_domain::WorkspaceKind;

    fn ws(dir: &Path, name: &str) -> Workspace {
        create_workspace(&dir.join(name), name, WorkspaceKind::General).expect("create")
    }

    #[test]
    fn missing_and_corrupt_files_load_empty() {
        let dir = tempfile::tempdir().expect("tmp");
        let p = dir.path().join("sub/registry.json");
        assert!(Registry::load(&p).expect("load").list().is_empty());
        fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
        fs::write(&p, "{ not json").expect("write");
        assert!(Registry::load(&p).expect("load").list().is_empty());
    }

    #[test]
    fn touch_persists_upserts_and_orders() {
        let dir = tempfile::tempdir().expect("tmp");
        let p = dir.path().join("app/registry.json");
        let mut reg = Registry::load(&p).expect("load");
        let mut a = ws(dir.path(), "a");
        let mut b = ws(dir.path(), "b");
        a.last_opened = 1000;
        b.last_opened = 2000;
        reg.touch(&a).expect("touch");
        reg.touch(&b).expect("touch");
        let names: Vec<_> = reg.list().into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["b", "a"]);

        a.last_opened = 3000;
        reg.touch(&a).expect("touch again");
        let reloaded = Registry::load(&p).expect("reload");
        let list = reloaded.list();
        assert_eq!(list.len(), 2, "upsert, not duplicate");
        assert_eq!(list[0].name, "a");
        assert_eq!(list[0].last_opened, 3000);
        assert!(!dir.path().join("app/registry.json.tmp").exists());
    }

    #[test]
    fn availability_tracks_disk() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut reg = Registry::load(&dir.path().join("r.json")).expect("load");
        let a = ws(dir.path(), "a");
        reg.touch(&a).expect("touch");
        assert!(reg.list()[0].available);
        fs::remove_dir_all(dir.path().join("a")).expect("rm");
        assert!(!reg.list()[0].available);
    }

    #[test]
    fn remove_reports_presence() {
        let dir = tempfile::tempdir().expect("tmp");
        let p = dir.path().join("r.json");
        let mut reg = Registry::load(&p).expect("load");
        let a = ws(dir.path(), "a");
        reg.touch(&a).expect("touch");
        assert!(reg.remove(&a.id).expect("remove"));
        assert!(!reg.remove(&a.id).expect("remove again"));
        assert!(Registry::load(&p).expect("reload").list().is_empty());
    }

    #[test]
    fn legacy_fixture_entries_stay_on_disk_and_leave_real_workspaces_visible() {
        let temp = crate::workspace::canonical_path(&std::env::temp_dir());
        let dir = tempfile::tempdir().expect("tmp");
        let p = dir.path().join("registry.json");
        let mut registry = Registry::load(&p).expect("registry");
        let real = ws(dir.path(), "Real project");
        let fixture = Workspace {
            id: "fixture".parse().expect("id"),
            root: temp
                .join("ros-literature-e2e-aa2a54238b4106b986c12a416dae4fa1/other-workspace")
                .to_string_lossy()
                .into_owned(),
            ..real.clone()
        };
        registry.touch(&real).expect("real entry");
        registry.touch(&fixture).expect("legacy entry");
        assert_eq!(
            registry
                .list()
                .iter()
                .map(|item| &item.id)
                .collect::<Vec<_>>(),
            [&real.id]
        );
        assert!(
            fs::read_to_string(&p)
                .expect("unchanged registry")
                .contains(fixture.id.as_str())
        );
        assert!(is_legacy_fixture(&temp.join("ros-e2e/kb-ws"), &temp));
        assert!(!is_legacy_fixture(
            &temp.join("ros-study-e2e-my-study/workspace"),
            &temp
        ));
        assert!(!is_legacy_fixture(&dir.path().join("ros-e2e/kb-ws"), &temp));
    }
}
