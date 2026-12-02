//! One-time move of per-install data from the ResearchOS identifier to ALL-IN-ONE's.
//!
//! Runs before Tauri starts so the WebView profile (localStorage: theme, onboarding, view
//! choices) moves along with the registry, settings and MCP permissions. API keys stay in the
//! OS keyring under the unchanged service name.

use std::path::{Path, PathBuf};

pub const OLD_IDENTIFIER: &str = "app.researchos.desktop";

/// Rename `<base>/<old>` to `<base>/<new>` for each base when only the old folder exists.
/// Returns the folders moved. Failures are reported and skipped (the app starts fresh).
pub fn migrate(bases: &[PathBuf], old: &str, new: &str) -> Vec<PathBuf> {
    let mut moved = Vec::new();
    for base in bases {
        let (from, to) = (base.join(old), base.join(new));
        if from.is_dir() && !to.exists() {
            match std::fs::rename(&from, &to) {
                Ok(()) => moved.push(to),
                Err(error) => eprintln!(
                    "[all-in-one] could not move {} to {}: {error}",
                    from.display(),
                    to.display()
                ),
            }
        }
    }
    moved
}

/// Every OS folder Tauri and the WebView keep per-identifier data in (deduplicated).
pub fn app_bases() -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = [
        dirs::data_dir(),
        dirs::data_local_dir(),
        dirs::config_dir(),
        dirs::cache_dir(),
    ]
    .into_iter()
    .flatten()
    .collect();
    #[cfg(target_os = "macos")]
    if let Some(home) = dirs::home_dir() {
        bases.push(home.join("Library").join("WebKit"));
    }
    bases.sort();
    bases.dedup();
    bases
}

pub fn run(new_identifier: &str) {
    if crate::state::harness_env("RESEARCHOS_APP_DATA_DIR").is_some() {
        return;
    }
    for dir in migrate(&app_bases(), OLD_IDENTIFIER, new_identifier) {
        crate::trace(&format!("migrated {}", display(&dir)));
    }
}

fn display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_only_when_the_new_folder_is_absent() {
        let a = tempfile::tempdir().expect("a");
        let b = tempfile::tempdir().expect("b");
        let c = tempfile::tempdir().expect("c");
        std::fs::create_dir(a.path().join(OLD_IDENTIFIER)).expect("old");
        std::fs::write(a.path().join(OLD_IDENTIFIER).join("registry.json"), "{}").expect("w");
        std::fs::create_dir(b.path().join(OLD_IDENTIFIER)).expect("old");
        std::fs::create_dir(b.path().join("app.allinone.desktop")).expect("new");
        let bases = [
            a.path().to_path_buf(),
            b.path().to_path_buf(),
            c.path().to_path_buf(),
        ];
        let moved = migrate(&bases, OLD_IDENTIFIER, "app.allinone.desktop");
        assert_eq!(moved, [a.path().join("app.allinone.desktop")]);
        assert!(
            a.path()
                .join("app.allinone.desktop/registry.json")
                .is_file()
        );
        assert!(!a.path().join(OLD_IDENTIFIER).exists());
        assert!(
            b.path().join(OLD_IDENTIFIER).exists(),
            "both exist: left alone"
        );
        assert!(migrate(&bases, OLD_IDENTIFIER, "app.allinone.desktop").is_empty());
    }
}
