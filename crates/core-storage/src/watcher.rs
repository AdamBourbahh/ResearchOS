//! Debounced file watcher that feeds the index.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use core_domain::IndexEvent;
use notify::{EventKind, RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, Debouncer, RecommendedCache, new_debouncer};

use crate::index::{Index, rel_is_ignored};
use crate::workspace::canonical_path;
use crate::{Result, StorageError};

const DEBOUNCE: Duration = Duration::from_millis(200);

/// Watches a workspace and keeps the [`Index`] up to date. Dropping it stops watching.
pub struct WorkspaceWatcher {
    _debouncer: Debouncer<RecommendedWatcher, RecommendedCache>,
}

impl fmt::Debug for WorkspaceWatcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WorkspaceWatcher")
    }
}

fn watch_error(e: notify::Error) -> StorageError {
    StorageError::Io(std::io::Error::other(e))
}

impl WorkspaceWatcher {
    /// Start watching `root` recursively. `index.apply_changes` runs on the debouncer's
    /// own thread; `on_event` is called from there too.
    pub fn start(
        root: &Path,
        index: Arc<Index>,
        on_event: impl Fn(IndexEvent) + Send + Sync + 'static,
    ) -> Result<Self> {
        let root = canonical_path(root);
        let idx = Arc::clone(&index);
        let mut debouncer =
            new_debouncer(DEBOUNCE, None, move |res: DebounceEventResult| match res {
                Ok(events) => {
                    let paths: BTreeSet<PathBuf> = events
                        .into_iter()
                        .filter(|e| !matches!(e.event.kind, EventKind::Access(_)))
                        .flat_map(|e| e.event.paths.clone())
                        .collect();
                    handle_batch(&idx, paths, &on_event);
                }
                Err(errors) => {
                    let message = errors
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("; ");
                    on_event(IndexEvent::Error { message });
                }
            })
            .map_err(watch_error)?;
        debouncer
            .watch(&root, RecursiveMode::Recursive)
            .map_err(watch_error)?;
        Ok(Self {
            _debouncer: debouncer,
        })
    }
}

fn handle_batch(index: &Index, paths: BTreeSet<PathBuf>, on_event: &dyn Fn(IndexEvent)) {
    let relevant: Vec<(PathBuf, String)> = paths
        .into_iter()
        .filter_map(|p| {
            let rel = index.relativise(&p)?;
            (!rel_is_ignored(&rel)).then_some((p, rel))
        })
        .collect();
    if relevant.is_empty() {
        return;
    }
    let abs: Vec<PathBuf> = relevant.iter().map(|(p, _)| p.clone()).collect();
    match index.apply_changes(&abs) {
        Ok(stats)
            if stats.indexed > 0
                || stats.removed > 0
                || relevant.iter().any(|(_, path)| {
                    matches!(path.as_str(), "library" | "sota")
                        || path.starts_with("library/")
                        || path.starts_with("sota/")
                        || path == "courses"
                        || path.starts_with("courses/")
                        || path.to_ascii_lowercase().ends_with(".pdf")
                }) =>
        {
            on_event(IndexEvent::Changed {
                stats,
                paths: relevant.into_iter().map(|(_, rel)| rel).collect(),
            })
        }
        Ok(_) => {}
        Err(e) => on_event(IndexEvent::Error {
            message: e.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::mpsc;
    use std::time::Instant;

    fn wait_for_changed(
        rx: &mpsc::Receiver<IndexEvent>,
        timeout: Duration,
        pred: impl Fn(&[String]) -> bool,
    ) -> Option<IndexEvent> {
        let deadline = Instant::now() + timeout;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(ev @ IndexEvent::Changed { .. }) => {
                    if let IndexEvent::Changed { paths, .. } = &ev
                        && pred(paths)
                    {
                        return Some(ev);
                    }
                }
                Ok(IndexEvent::Error { message }) => panic!("watcher error: {message}"),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
        None
    }

    #[test]
    fn create_modify_delete_emit_changed_events() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path();
        fs::create_dir_all(root.join("notes")).expect("mkdir");
        let index = Arc::new(Index::open(root).expect("open"));
        let (tx, rx) = mpsc::channel();
        let tx = parking_lot::Mutex::new(tx);
        let _watcher = WorkspaceWatcher::start(root, Arc::clone(&index), move |ev| {
            let _ = tx.lock().send(ev);
        })
        .expect("start");

        fs::write(root.join("notes/new.md"), "# Fresh Note\nhello").expect("write");
        let ev = wait_for_changed(&rx, Duration::from_secs(5), |p| {
            p.iter().any(|x| x == "notes/new.md")
        })
        .expect("Changed event for created file");
        let IndexEvent::Changed { stats, .. } = ev else {
            unreachable!("filtered above");
        };
        assert_eq!(stats.notes, 1);
        assert_eq!(index.list_notes().expect("list")[0].title, "Fresh Note");

        fs::write(root.join("notes/ignored.txt"), "x").expect("write");
        fs::remove_file(root.join("notes/new.md")).expect("rm");
        wait_for_changed(&rx, Duration::from_secs(5), |p| {
            p.iter().any(|x| x == "notes/new.md")
        })
        .expect("Changed event for deleted file");
        assert!(index.list_notes().expect("list").is_empty());
    }

    #[test]
    fn ignored_directories_produce_no_events() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path();
        fs::create_dir_all(root.join(".git")).expect("mkdir");
        let index = Arc::new(Index::open(root).expect("open"));
        let (tx, rx) = mpsc::channel();
        let tx = parking_lot::Mutex::new(tx);
        let _w = WorkspaceWatcher::start(root, Arc::clone(&index), move |ev| {
            let _ = tx.lock().send(ev);
        })
        .expect("start");
        fs::write(root.join(".git/x.md"), "# git").expect("write");
        assert!(wait_for_changed(&rx, Duration::from_secs(1), |_| true).is_none());
        assert_eq!(index.stats().expect("stats").notes, 0);
    }

    #[test]
    fn missing_root_is_an_error() {
        let dir = tempfile::tempdir().expect("tmp");
        let gone = dir.path().join("nope");
        let index = Arc::new(Index::open(dir.path()).expect("open"));
        assert!(WorkspaceWatcher::start(&gone, index, |_| {}).is_err());
    }
}
