//! The workspace's link to a Gemini Notebook (`.researchos/notebooklm.json`, synced with the
//! library) and hash-based source sync: a file is uploaded again only when its SHA-256
//! changed since its last upload.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use core_domain::{
    NOTEBOOKLM_BINDING_PATH, NlmAnswer, NlmSource, NotebookBinding, SourceSyncState,
    SourceSyncStatus, SyncFailure, SyncReport, SyncedSource, UnixMillis,
};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};

use crate::agent_context::{atomic_write, notebook_text, walk_files};
use crate::nlm::{Nlm, NlmError, Result};
use crate::runner::Runner;

/// Extensions NotebookLM accepts as uploaded files.
pub const NATIVE_EXTENSIONS: [&str; 7] = ["pdf", "md", "txt", "docx", "csv", "pptx", "epub"];
/// Extensions uploaded as a Markdown conversion (NotebookLM rejects the originals).
pub const CONVERTED_EXTENSIONS: [&str; 2] = ["tex", "ipynb"];

fn extension(rel: &str) -> Option<String> {
    Some(rel.rsplit_once('.')?.1.to_ascii_lowercase())
}

/// Whether `rel` can become a notebook source.
pub fn syncable(rel: &str) -> bool {
    extension(rel).is_some_and(|ext| {
        NATIVE_EXTENSIONS.contains(&ext.as_str()) || CONVERTED_EXTENSIONS.contains(&ext.as_str())
    })
}

pub fn load(root: &Path) -> Result<NotebookBinding> {
    match fs::read(root.join(NOTEBOOKLM_BINDING_PATH)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|e| NlmError::Parse(format!("{NOTEBOOKLM_BINDING_PATH}: {e}"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(NotebookBinding::default()),
        Err(e) => Err(e.into()),
    }
}

pub fn save(root: &Path, binding: &NotebookBinding) -> Result<()> {
    let json = serde_json::to_vec_pretty(binding).map_err(|e| NlmError::Parse(e.to_string()))?;
    atomic_write(&root.join(NOTEBOOKLM_BINDING_PATH), &json)?;
    Ok(())
}

/// The workspace file a remote source was uploaded from.
pub fn path_of<'a>(binding: &'a NotebookBinding, source_id: &str) -> Option<&'a str> {
    binding
        .synced_sources
        .iter()
        .find(|(_, s)| s.remote_source_id == source_id)
        .map(|(path, _)| path.as_str())
}

/// Fill in which workspace file each source and citation came from.
pub fn annotate_sources(binding: &NotebookBinding, sources: &mut [NlmSource]) {
    for s in sources {
        s.path = path_of(binding, &s.id).map(str::to_owned);
    }
}

pub fn annotate_answer(binding: &NotebookBinding, answer: &mut NlmAnswer) {
    for c in &mut answer.citations {
        c.path = path_of(binding, &c.source_id).map(str::to_owned);
    }
}

fn mtime_ms(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// SHA-256 per file, recomputed only when its mtime or size changes.
#[derive(Debug, Default)]
pub struct HashCache(Mutex<HashMap<PathBuf, (i64, u64, String)>>);

impl HashCache {
    pub fn sha256(&self, abs: &Path) -> std::io::Result<String> {
        let meta = fs::metadata(abs)?;
        let key = (mtime_ms(&meta), meta.len());
        if let Some((m, s, hash)) = self.0.lock().get(abs)
            && (*m, *s) == key
        {
            return Ok(hash.clone());
        }
        let mut file = fs::File::open(abs)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0_u8; 64 * 1024];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        let hash: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        self.0
            .lock()
            .insert(abs.to_path_buf(), (key.0, key.1, hash.clone()));
        Ok(hash)
    }
}

/// Sync state of every file that can become a source.
pub fn statuses(
    root: &Path,
    binding: &NotebookBinding,
    cache: &HashCache,
) -> Vec<SourceSyncStatus> {
    walk_files(root)
        .into_iter()
        .filter(|rel| syncable(rel))
        .map(|rel| {
            let synced = binding.synced_sources.get(&rel);
            let state = match synced {
                None => SourceSyncState::NotSynced,
                Some(s) => match cache.sha256(&root.join(&rel)) {
                    Ok(hash) if hash == s.sha256 => SourceSyncState::Synced,
                    _ => SourceSyncState::ModifiedLocally,
                },
            };
            SourceSyncStatus {
                remote_source_id: synced.map(|s| s.remote_source_id.clone()),
                path: rel,
                state,
            }
        })
        .collect()
}

/// The file to upload for `rel`: the file itself, or a Markdown conversion in `tmp`.
fn upload_file(root: &Path, rel: &str, tmp: &Path) -> std::result::Result<PathBuf, String> {
    let abs = root.join(rel);
    let ext = extension(rel).unwrap_or_default();
    if NATIVE_EXTENSIONS.contains(&ext.as_str()) {
        return Ok(abs);
    }
    let text = match ext.as_str() {
        "tex" => fs::read_to_string(&abs).map_err(|e| e.to_string())?,
        "ipynb" => notebook_text(&abs)?,
        _ => return Err(format!("{rel} cannot be a notebook source")),
    };
    let name = Path::new(rel)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "source".into());
    let out = tmp.join(format!("{name}.md"));
    fs::write(&out, format!("Source file: {rel}\n\n{text}")).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Upload `rels` to the bound notebook. Unchanged files are skipped, changed ones replace
/// their previous source. The binding is saved after every upload, so an interrupted sync
/// keeps its progress. An expired login stops the whole sync.
pub fn sync<R: Runner>(
    nlm: &Nlm<R>,
    root: &Path,
    binding: &mut NotebookBinding,
    rels: &[String],
    cache: &HashCache,
    now: UnixMillis,
) -> Result<SyncReport> {
    let notebook = binding
        .notebook_id
        .clone()
        .ok_or_else(|| NlmError::Failed("link this workspace to a notebook first".into()))?;
    let tmp = tempfile::tempdir()?;
    let mut report = SyncReport::default();
    for rel in rels {
        let rel = rel.replace('\\', "/");
        let fail = |message: String| SyncFailure {
            path: rel.clone(),
            message,
        };
        if !syncable(&rel) {
            report
                .failed
                .push(fail("this file type cannot be a notebook source".into()));
            continue;
        }
        let hash = match cache.sha256(&root.join(&rel)) {
            Ok(h) => h,
            Err(e) => {
                report.failed.push(fail(e.to_string()));
                continue;
            }
        };
        let previous = binding.synced_sources.get(&rel).cloned();
        if previous.as_ref().is_some_and(|p| p.sha256 == hash) {
            report.synced.push(rel);
            continue;
        }
        let file = match upload_file(root, &rel, tmp.path()) {
            Ok(f) => f,
            Err(e) => {
                report.failed.push(fail(e));
                continue;
            }
        };
        let id = match nlm.add_file(&notebook, &file) {
            Ok(id) => id,
            Err(e @ NlmError::AuthExpired(_)) => return Err(e),
            Err(e) => {
                report.failed.push(fail(e.to_string()));
                continue;
            }
        };
        if let Some(old) = previous {
            // The new upload is in; a stale old source that cannot be removed is not fatal.
            if let Err(e @ NlmError::AuthExpired(_)) = nlm.delete_source(&old.remote_source_id) {
                return Err(e);
            }
        }
        binding.synced_sources.insert(
            rel.clone(),
            SyncedSource {
                remote_source_id: id,
                sha256: hash,
                last_synced_at: now,
            },
        );
        save(root, binding)?;
        report.synced.push(rel);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::fake::FakeRunner;

    fn workspace() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tmp");
        fs::create_dir_all(dir.path().join("notes")).expect("mkdir");
        fs::write(dir.path().join("notes/waves.md"), "# Waves").expect("md");
        fs::write(dir.path().join("eigen.tex"), "\\section{Eigen}").expect("tex");
        fs::write(dir.path().join("photo.heic.bin"), "x").expect("bin");
        dir
    }

    fn bound() -> NotebookBinding {
        NotebookBinding {
            notebook_id: Some("nb".into()),
            ..NotebookBinding::default()
        }
    }

    fn added(id: &str) -> String {
        format!(r#"{{"source_type":"file","source_id":"{id}","title":"x"}}"#)
    }

    #[test]
    fn statuses_follow_hashes() {
        let dir = workspace();
        let cache = HashCache::default();
        let mut binding = bound();
        let all = statuses(dir.path(), &binding, &cache);
        let paths: Vec<_> = all.iter().map(|s| (s.path.as_str(), s.state)).collect();
        assert!(paths.contains(&("notes/waves.md", SourceSyncState::NotSynced)));
        assert!(paths.contains(&("eigen.tex", SourceSyncState::NotSynced)));
        assert_eq!(paths.len(), 2, "unsupported files are not listed");

        let hash = cache
            .sha256(&dir.path().join("notes/waves.md"))
            .expect("hash");
        binding.synced_sources.insert(
            "notes/waves.md".into(),
            SyncedSource {
                remote_source_id: "s1".into(),
                sha256: hash,
                last_synced_at: 1,
            },
        );
        let state = |b: &NotebookBinding| {
            statuses(dir.path(), b, &cache)
                .into_iter()
                .find(|s| s.path == "notes/waves.md")
                .map(|s| s.state)
        };
        assert_eq!(state(&binding), Some(SourceSyncState::Synced));
        std::thread::sleep(std::time::Duration::from_millis(10));
        fs::write(dir.path().join("notes/waves.md"), "# Waves, edited").expect("edit");
        assert_eq!(state(&binding), Some(SourceSyncState::ModifiedLocally));
    }

    #[test]
    fn sync_uploads_converts_skips_and_replaces() {
        let dir = workspace();
        let cache = HashCache::default();
        let mut binding = bound();
        let runner = FakeRunner::default().ok(&added("s1")).ok(&added("s2"));
        let nlm = Nlm::new(runner);
        let rels = vec!["notes/waves.md".to_owned(), "eigen.tex".to_owned()];
        let report = sync(&nlm, dir.path(), &mut binding, &rels, &cache, 5).expect("sync");
        assert_eq!(report.synced, rels);
        assert!(report.failed.is_empty());
        assert_eq!(binding.synced_sources["eigen.tex"].remote_source_id, "s2");
        assert_eq!(load(dir.path()).expect("saved"), binding);
        {
            let calls = nlm_calls(&nlm);
            assert!(calls[0][4].ends_with("notes/waves.md"));
            assert!(
                calls[1][4].ends_with("eigen.tex.md"),
                "tex goes up as Markdown"
            );
        }

        // Unchanged: nothing is uploaded again.
        let report = sync(&nlm, dir.path(), &mut binding, &rels, &cache, 6).expect("again");
        assert_eq!(report.synced.len(), 2);
        assert_eq!(nlm_calls(&nlm).len(), 2);
    }

    fn nlm_calls(nlm: &Nlm<FakeRunner>) -> Vec<Vec<String>> {
        nlm.runner().calls.lock().clone()
    }

    #[test]
    fn changed_files_replace_their_source_and_auth_errors_stop() {
        let dir = workspace();
        let cache = HashCache::default();
        let mut binding = bound();
        binding.synced_sources.insert(
            "notes/waves.md".into(),
            SyncedSource {
                remote_source_id: "old".into(),
                sha256: "stale".into(),
                last_synced_at: 1,
            },
        );
        let runner = FakeRunner::default()
            .ok(&added("new"))
            .ok(r#"{"status":"success","deleted_count":1}"#)
            .fail("", "Error: Cookies have expired");
        let nlm = Nlm::new(runner);
        let rels = vec!["notes/waves.md".to_owned(), "eigen.tex".to_owned()];
        let err = sync(&nlm, dir.path(), &mut binding, &rels, &cache, 9).expect_err("auth");
        assert!(matches!(err, NlmError::AuthExpired(_)));
        assert_eq!(
            binding.synced_sources["notes/waves.md"].remote_source_id,
            "new"
        );
        assert_eq!(nlm_calls(&nlm)[1][..3], ["source", "delete", "old"]);
        assert_eq!(load(dir.path()).expect("progress kept"), binding);
    }

    #[test]
    fn unbound_workspaces_cannot_sync_and_paths_map_back() {
        let dir = workspace();
        let nlm = Nlm::new(FakeRunner::default());
        let mut unbound = NotebookBinding::default();
        assert!(
            sync(
                &nlm,
                dir.path(),
                &mut unbound,
                &[],
                &HashCache::default(),
                0
            )
            .is_err()
        );
        let mut binding = bound();
        binding.synced_sources.insert(
            "a.md".into(),
            SyncedSource {
                remote_source_id: "s9".into(),
                sha256: String::new(),
                last_synced_at: 0,
            },
        );
        assert_eq!(path_of(&binding, "s9"), Some("a.md"));
        assert_eq!(path_of(&binding, "zz"), None);
    }
}
