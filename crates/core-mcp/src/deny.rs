//! `agentRules.denyPaths`: workspace-relative globs agents must never read.
//!
//! Matching is case-insensitive (fail closed on case-insensitive file systems), `*` does
//! not cross `/`, and a pattern also denies everything below it (`private` denies
//! `private/a.md`).

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

use crate::McpError;

#[derive(Debug, Clone)]
pub struct DenyRules {
    set: GlobSet,
}

fn normalise(path: &str) -> String {
    let p = path.replace('\\', "/");
    let mut p = p.as_str();
    loop {
        if let Some(rest) = p.strip_prefix("./") {
            p = rest;
        } else if let Some(rest) = p.strip_prefix('/') {
            p = rest;
        } else {
            break;
        }
    }
    p.trim_end_matches('/').to_owned()
}

impl DenyRules {
    pub fn new(patterns: &[String]) -> Result<Self, McpError> {
        let mut builder = GlobSetBuilder::new();
        for raw in patterns {
            let pattern = normalise(raw);
            if pattern.is_empty() {
                continue;
            }
            for p in [pattern.clone(), format!("{pattern}/**")] {
                let glob = GlobBuilder::new(&p)
                    .case_insensitive(true)
                    .literal_separator(true)
                    .backslash_escape(false)
                    .build()
                    .map_err(|e| McpError::Config(format!("denyPaths {raw:?}: {e}")))?;
                builder.add(glob);
            }
        }
        let set = builder
            .build()
            .map_err(|e| McpError::Config(format!("denyPaths: {e}")))?;
        Ok(Self { set })
    }

    /// True when the workspace-relative `path` (or a parent folder) is denied.
    pub fn denies(&self, path: &str) -> bool {
        let p = normalise(path);
        !p.is_empty() && self.set.is_match(&p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(p: &[&str]) -> DenyRules {
        DenyRules::new(&p.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()).expect("rules")
    }

    #[test]
    fn globs_and_folders() {
        let r = rules(&[
            "private/**",
            "secrets",
            "*.key",
            "notes/draft-*.md",
            "./grants/",
        ]);
        assert!(r.denies("private/a.md"));
        assert!(r.denies("Private/Deep/b.md"));
        assert!(r.denies("secrets/x.md"));
        assert!(r.denies("secrets"));
        assert!(r.denies("api.key"));
        assert!(!r.denies("dir/api.key"), "* does not cross /");
        assert!(r.denies("notes/draft-1.md"));
        assert!(!r.denies("notes/final.md"));
        assert!(r.denies(r"grants\2026\budget.md"));
        assert!(r.denies("/private/x"));
        assert!(!r.denies(""));
        assert!(!rules(&[]).denies("anything.md"));
        assert!(!rules(&[""]).denies("anything.md"));
    }

    #[test]
    fn invalid_glob_is_a_config_error() {
        let err = DenyRules::new(&["a[".to_owned()]).expect_err("bad glob");
        assert!(matches!(err, McpError::Config(_)));
    }
}
