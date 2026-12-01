//! API key storage: OS keyring first, `RESEARCHOS_<ID>_API_KEY` env var as fallback.
//!
//! All calls are blocking (OS credential APIs / D-Bus); async callers wrap them in
//! `spawn_blocking`. Secrets never appear in `Debug`/`Display` output.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use parking_lot::Mutex;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Keyring service name shared by every provider entry (account = provider id).
pub const KEYRING_SERVICE: &str = "app.researchos.desktop";

/// An API key. Prints as `***`; read it only with [`Secret::expose`] when building a request.
/// The buffer is overwritten with zeros when the value is dropped.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeystoreError {
    #[error("invalid provider id for the keystore: {0:?}")]
    InvalidId(String),
    #[error("credential store error: {0}")]
    Backend(String),
}

pub trait SecretStore: Send + Sync {
    fn get(&self, id: &str) -> Result<Option<Secret>, KeystoreError>;
    fn set(&self, id: &str, secret: &Secret) -> Result<(), KeystoreError>;
    /// Deleting a missing entry is not an error.
    fn delete(&self, id: &str) -> Result<(), KeystoreError>;
    fn has(&self, id: &str) -> Result<bool, KeystoreError> {
        Ok(self.get(id)?.is_some())
    }
}

fn check_id(id: &str) -> Result<(), KeystoreError> {
    let ok = !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'));
    if ok {
        Ok(())
    } else {
        Err(KeystoreError::InvalidId(id.to_owned()))
    }
}

/// OS credential store (Windows Credential Manager, macOS Keychain, Secret Service).
#[derive(Debug, Clone)]
pub struct KeyringStore {
    service: String,
}

impl KeyringStore {
    pub fn new() -> Self {
        Self::with_service(KEYRING_SERVICE)
    }

    /// A store under another service name (used to isolate tests).
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, id: &str) -> Result<keyring::Entry, KeystoreError> {
        check_id(id)?;
        keyring::Entry::new(&self.service, id).map_err(backend)
    }
}

impl Default for KeyringStore {
    fn default() -> Self {
        Self::new()
    }
}

fn backend(e: keyring::Error) -> KeystoreError {
    KeystoreError::Backend(e.to_string())
}

impl SecretStore for KeyringStore {
    fn get(&self, id: &str) -> Result<Option<Secret>, KeystoreError> {
        match self.entry(id)?.get_password() {
            Ok(v) => Ok(Some(Secret(v))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(backend(e)),
        }
    }

    fn set(&self, id: &str, secret: &Secret) -> Result<(), KeystoreError> {
        self.entry(id)?
            .set_password(secret.expose())
            .map_err(backend)
    }

    fn delete(&self, id: &str) -> Result<(), KeystoreError> {
        match self.entry(id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(backend(e)),
        }
    }
}

/// Process-local store for tests and ephemeral sessions.
#[derive(Debug, Default)]
pub struct InMemoryStore {
    entries: Mutex<HashMap<String, Secret>>,
}

impl InMemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for InMemoryStore {
    fn get(&self, id: &str) -> Result<Option<Secret>, KeystoreError> {
        check_id(id)?;
        Ok(self.entries.lock().get(id).cloned())
    }

    fn set(&self, id: &str, secret: &Secret) -> Result<(), KeystoreError> {
        check_id(id)?;
        self.entries.lock().insert(id.to_owned(), secret.clone());
        Ok(())
    }

    fn delete(&self, id: &str) -> Result<(), KeystoreError> {
        check_id(id)?;
        self.entries.lock().remove(id);
        Ok(())
    }
}

/// `RESEARCHOS_<ID>_API_KEY` with `-`/`:`/`.` mapped to `_`, uppercased.
pub fn env_var_name(id: &str) -> String {
    let id: String = id
        .chars()
        .map(|c| match c {
            '-' | ':' | '.' => '_',
            c => c.to_ascii_uppercase(),
        })
        .collect();
    format!("RESEARCHOS_{id}_API_KEY")
}

type EnvLookup = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Reads from `inner`; when it has no entry, falls back to the env var. Writes go to `inner`.
pub struct WithEnvFallback<S> {
    inner: S,
    lookup: EnvLookup,
}

impl<S: SecretStore> WithEnvFallback<S> {
    /// Fallback to the real process environment.
    pub fn new(inner: S) -> Self {
        Self::with_lookup(inner, |name| std::env::var(name).ok())
    }

    /// Fallback to a custom variable lookup (tests: no process-global env mutation).
    pub fn with_lookup(
        inner: S,
        lookup: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            inner,
            lookup: Arc::new(lookup),
        }
    }
}

impl<S> fmt::Debug for WithEnvFallback<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WithEnvFallback").finish_non_exhaustive()
    }
}

impl<S: SecretStore> SecretStore for WithEnvFallback<S> {
    fn get(&self, id: &str) -> Result<Option<Secret>, KeystoreError> {
        if let Some(s) = self.inner.get(id)? {
            return Ok(Some(s));
        }
        Ok((self.lookup)(&env_var_name(id))
            .map(zeroize::Zeroizing::new)
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .map(Secret))
    }

    fn set(&self, id: &str, secret: &Secret) -> Result<(), KeystoreError> {
        self.inner.set(id, secret)
    }

    fn delete(&self, id: &str) -> Result<(), KeystoreError> {
        self.inner.delete(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_never_prints() {
        let s = Secret::new("sk-ant-very-secret");
        assert_eq!(format!("{s:?} {s}"), "*** ***");
        assert_eq!(s.expose(), "sk-ant-very-secret");
        assert!(!format!("{:?}", Some(s)).contains("sk-"));
    }

    #[test]
    fn secret_is_wiped_on_drop() {
        fn assert_zeroize_on_drop<T: ZeroizeOnDrop>() {}
        assert_zeroize_on_drop::<Secret>();
        let mut s = Secret::new("sk-wipe-me");
        s.zeroize();
        assert_eq!(s.expose(), "");
    }

    #[test]
    fn in_memory_crud_and_id_validation() {
        let st = InMemoryStore::new();
        assert!(!st.has("openai").expect("has"));
        st.set("openai", &Secret::new("k1")).expect("set");
        assert_eq!(st.get("openai").expect("get"), Some(Secret::new("k1")));
        assert!(st.has("openai").expect("has"));
        st.delete("openai").expect("del");
        st.delete("openai").expect("del twice");
        assert_eq!(st.get("openai").expect("get"), None);
        assert!(matches!(st.get("a b"), Err(KeystoreError::InvalidId(_))));
        assert!(st.set("compat:local-llm", &Secret::new("x")).is_ok());
    }

    #[test]
    fn env_names() {
        assert_eq!(env_var_name("anthropic"), "RESEARCHOS_ANTHROPIC_API_KEY");
        assert_eq!(
            env_var_name("compat:open-router"),
            "RESEARCHOS_COMPAT_OPEN_ROUTER_API_KEY"
        );
    }

    #[test]
    fn env_fallback_only_when_store_is_empty() {
        let inner = InMemoryStore::new();
        inner
            .set("openai", &Secret::new("from-store"))
            .expect("set");
        let st = WithEnvFallback::with_lookup(inner, |name| match name {
            "RESEARCHOS_OPENAI_API_KEY" => Some("from-env".into()),
            "RESEARCHOS_GEMINI_API_KEY" => Some(" g-env \n".into()),
            "RESEARCHOS_DEEPSEEK_API_KEY" => Some("  ".into()),
            _ => None,
        });
        assert_eq!(
            st.get("openai").expect("get"),
            Some(Secret::new("from-store"))
        );
        assert_eq!(st.get("gemini").expect("get"), Some(Secret::new("g-env")));
        assert!(!st.has("deepseek").expect("has"));
        assert!(!st.has("anthropic").expect("has"));
        st.set("anthropic", &Secret::new("a")).expect("set");
        assert!(st.has("anthropic").expect("has"));
        st.delete("openai").expect("del");
        assert_eq!(
            st.get("openai").expect("get"),
            Some(Secret::new("from-env"))
        );
        assert!(format!("{st:?}").starts_with("WithEnvFallback"));
    }

    /// Touches the real OS credential store under an isolated, randomised service name.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn keyring_round_trip() {
        let service = format!("{KEYRING_SERVICE}.test-{}", std::process::id());
        let st = KeyringStore::with_service(service);
        st.delete("anthropic").expect("clean");
        assert!(!st.has("anthropic").expect("has"));
        st.set("anthropic", &Secret::new("sk-test")).expect("set");
        assert_eq!(
            st.get("anthropic").expect("get"),
            Some(Secret::new("sk-test"))
        );
        st.delete("anthropic").expect("del");
        assert_eq!(st.get("anthropic").expect("get"), None);
        assert!(KeyringStore::default().get("bad id").is_err());
        assert!(format!("{:?}", KeyringStore::new()).contains(KEYRING_SERVICE));
    }
}
