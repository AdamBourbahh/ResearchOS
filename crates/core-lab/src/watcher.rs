use crate::{Lab, LabError, Result};
use core_domain::IndexEvent;
use notify::{EventKind, RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, Debouncer, RecommendedCache, new_debouncer};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

pub struct LabWatcher {
    _debouncer: Debouncer<RecommendedWatcher, RecommendedCache>,
    lab: Arc<Lab>,
}
impl std::fmt::Debug for LabWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LabWatcher")
    }
}
impl Drop for LabWatcher {
    fn drop(&mut self) {
        self.lab.cancel.store(true, Ordering::Release);
    }
}
impl LabWatcher {
    pub fn start(lab: Arc<Lab>, emit: impl Fn(IndexEvent) + Send + Sync + 'static) -> Result<Self> {
        let worker = Arc::clone(&lab);
        let mut debouncer = new_debouncer(
            Duration::from_millis(200),
            None,
            move |res: DebounceEventResult| match res {
                Ok(events) => {
                    let paths: Vec<_> = events
                        .into_iter()
                        .filter(|e| !matches!(e.event.kind, EventKind::Access(_)))
                        .flat_map(|e| e.event.paths.clone())
                        .filter(|p| {
                            p.strip_prefix(&worker.root).is_ok_and(|r| {
                                r.starts_with("experiments") || r.starts_with("hypotheses")
                            })
                        })
                        .collect();
                    if paths.is_empty() {
                        return;
                    }
                    match worker.scan(&paths, &mut |done, total| {
                        emit(IndexEvent::ScanProgress { done, total })
                    }) {
                        Ok(out) => {
                            for entity in out.changed {
                                emit(IndexEvent::EntityChanged { entity });
                            }
                            for message in out.errors {
                                emit(IndexEvent::Error { message });
                            }
                        }
                        Err(LabError::Cancelled) => {}
                        Err(e) => emit(IndexEvent::Error {
                            message: e.to_string(),
                        }),
                    }
                }
                Err(errors) => emit(IndexEvent::Error {
                    message: errors
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("; "),
                }),
            },
        )
        .map_err(|e| LabError::Io(std::io::Error::other(e)))?;
        debouncer
            .watch(&lab.root, RecursiveMode::Recursive)
            .map_err(|e| LabError::Io(std::io::Error::other(e)))?;
        Ok(Self {
            _debouncer: debouncer,
            lab,
        })
    }
}
