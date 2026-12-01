//! `AgentHub`: provider registry, sessions, context composition, streaming turns,
//! cost ledger. Blocking work (files, keyring, context sources) runs in `spawn_blocking`.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use core_domain::{
    AgentEvent, AgentProvider, AgentRules, AgentSession, AgentSessionCreate, AgentSessionSummary,
    AgentTranscript, ChatMessage, ChatRole, ContextChip, ContextEstimate, IpcError, IpcErrorCode,
    LedgerSummary, ModelInfo, ModelPrice, ProviderStatus, SessionId, TokenUsage, UnixMillis,
    WorkspaceId,
};
use parking_lot::{Mutex, RwLock};
use serde::Deserialize;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::adapter::{AgentAdapter, AgentError, CompletedTurn, PreparedRequest};
use crate::context::{ContextComposer, ContextError, ContextSource};
use crate::http::{build_client, now_ms};
use crate::keystore::{KeystoreError, Secret, SecretStore};
use crate::ledger::{Ledger, LedgerEntry, LedgerError};
use crate::pricing::{PriceTable, PricingError, cost_micro_usd};
use crate::providers::{Anthropic, Gemini, OpenAiCompat, anthropic, gemini, openai_compat};
use crate::sessions::{SessionError, SessionStore, new_session_id};

pub const PROVIDERS_FILE: &str = ".researchos/agents/providers.toml";
const COMPAT_PREFIX: &str = "compat:";
/// Provider id used for sessions whose compat endpoint is no longer configured.
pub const UNCONFIGURED_COMPAT_ID: &str = "compat:custom";

/// One `[[compat]]` entry of `providers.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompatEndpoint {
    pub name: String,
    pub endpoint: String,
    #[serde(default)]
    pub models: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProvidersToml {
    #[serde(default)]
    compat: Vec<CompatEndpoint>,
}

/// Parses `providers.toml` (`[[compat]] name/endpoint/models`).
pub fn parse_compat(text: &str) -> Result<Vec<CompatEndpoint>, HubError> {
    let raw: ProvidersToml =
        toml::from_str(text).map_err(|e| HubError::Config(format!("{PROVIDERS_FILE}: {e}")))?;
    let mut seen = HashSet::new();
    for c in &raw.compat {
        let name_ok = !c.name.is_empty()
            && c.name.len() <= 64
            && c.name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'));
        if !name_ok {
            return Err(HubError::Config(format!(
                "invalid compat name {:?}",
                c.name
            )));
        }
        if !(c.endpoint.starts_with("http://") || c.endpoint.starts_with("https://")) {
            return Err(HubError::Config(format!(
                "compat {:?}: endpoint must be an http(s) URL",
                c.name
            )));
        }
        if !seen.insert(c.name.as_str()) {
            return Err(HubError::Config(format!(
                "duplicate compat name {:?}",
                c.name
            )));
        }
    }
    Ok(raw.compat)
}

/// Loads `<root>/.researchos/agents/providers.toml`; missing file = no compat endpoints.
pub fn load_compat(workspace_root: &Path) -> Result<Vec<CompatEndpoint>, HubError> {
    match std::fs::read_to_string(workspace_root.join(PROVIDERS_FILE)) {
        Ok(text) => parse_compat(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(HubError::Config(format!("{PROVIDERS_FILE}: {e}"))),
    }
}

/// API origin overrides for the built-in providers (proxies, tests).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BaseUrls {
    pub anthropic: Option<String>,
    pub openai: Option<String>,
    pub deepseek: Option<String>,
    pub gemini: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HubError {
    #[error(transparent)]
    Agent(#[from] AgentError),
    #[error("session {0} already has a turn in flight")]
    Busy(String),
    #[error("unknown provider {0:?}")]
    UnknownProvider(String),
    #[error("invalid model id {0:?}")]
    InvalidModel(String),
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    #[error(transparent)]
    Context(#[from] ContextError),
    #[error(transparent)]
    Keystore(#[from] KeystoreError),
    #[error(transparent)]
    Pricing(#[from] PricingError),
    #[error("configuration error: {0}")]
    Config(String),
    #[error("background task failed: {0}")]
    Join(String),
}

impl From<HubError> for IpcError {
    fn from(e: HubError) -> Self {
        let code = match &e {
            HubError::Agent(a) => return a.clone().into(),
            HubError::Busy(_) => IpcErrorCode::Conflict,
            HubError::UnknownProvider(_) | HubError::InvalidModel(_) => IpcErrorCode::InvalidInput,
            HubError::Session(SessionError::NotFound(_)) => IpcErrorCode::NotFound,
            HubError::Session(SessionError::InvalidId(_)) => IpcErrorCode::InvalidInput,
            HubError::Pricing(PricingError::Parse(_)) | HubError::Config(_) => IpcErrorCode::Parse,
            HubError::Join(_) => IpcErrorCode::Internal,
            _ => IpcErrorCode::Io,
        };
        IpcError::new(code, e.to_string())
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, HubError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| HubError::Join(e.to_string()))
}

/// Removes the session from the in-flight set when the turn ends (any path).
struct InFlight<'a> {
    set: &'a Mutex<HashSet<SessionId>>,
    id: SessionId,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.set.lock().remove(&self.id);
    }
}

fn with_cost(ev: AgentEvent, price: Option<&ModelPrice>) -> AgentEvent {
    let cost = |u: TokenUsage| TokenUsage {
        cost_micro_usd: price.map_or(0, |p| cost_micro_usd(&u, p)),
        ..u
    };
    match ev {
        AgentEvent::Usage { usage } => AgentEvent::Usage { usage: cost(usage) },
        AgentEvent::Completed {
            stop_reason,
            message,
            usage,
            detail,
        } => AgentEvent::Completed {
            stop_reason,
            message,
            usage: cost(usage),
            detail,
        },
        other => other,
    }
}

pub struct AgentHub {
    workspace: WorkspaceId,
    keystore: Arc<dyn SecretStore>,
    source: Arc<dyn ContextSource>,
    rules: RwLock<AgentRules>,
    client: reqwest::Client,
    sessions: Arc<SessionStore>,
    ledger: Arc<Ledger>,
    prices: PriceTable,
    compat: Vec<CompatEndpoint>,
    base_urls: BaseUrls,
    in_flight: Mutex<HashSet<SessionId>>,
}

impl std::fmt::Debug for AgentHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentHub")
            .field("workspace", &self.workspace)
            .field("compat", &self.compat)
            .finish_non_exhaustive()
    }
}

impl AgentHub {
    /// Opens the hub for a workspace (blocking: reads `pricing.toml`, `providers.toml`,
    /// prepares the sessions dir and `.gitignore`).
    pub fn open(
        workspace_root: &Path,
        workspace: WorkspaceId,
        rules: AgentRules,
        keystore: Arc<dyn SecretStore>,
        source: Arc<dyn ContextSource>,
    ) -> Result<Self, HubError> {
        Ok(Self {
            workspace,
            keystore,
            source,
            rules: RwLock::new(rules),
            client: build_client()?,
            sessions: Arc::new(SessionStore::open(workspace_root)?),
            ledger: Arc::new(Ledger::new(workspace_root)),
            prices: PriceTable::load(workspace_root)?,
            compat: load_compat(workspace_root)?,
            base_urls: BaseUrls::default(),
            in_flight: Mutex::new(HashSet::new()),
        })
    }

    pub fn with_base_urls(mut self, base_urls: BaseUrls) -> Self {
        self.base_urls = base_urls;
        self
    }

    /// Replaces the workspace agent rules (after `workspace.toml` changes).
    pub fn set_rules(&self, rules: AgentRules) {
        *self.rules.write() = rules;
    }

    pub fn compat_endpoints(&self) -> &[CompatEndpoint] {
        &self.compat
    }

    /// Registry id of a provider (`compat:<name>` looked up by endpoint).
    pub fn provider_id(&self, provider: &AgentProvider) -> String {
        match provider {
            AgentProvider::Anthropic => anthropic::ID.to_owned(),
            AgentProvider::OpenAi => openai_compat::OPENAI_ID.to_owned(),
            AgentProvider::DeepSeek => openai_compat::DEEPSEEK_ID.to_owned(),
            AgentProvider::Gemini => gemini::ID.to_owned(),
            AgentProvider::OpenAiCompatible { endpoint } => self
                .compat
                .iter()
                .find(|c| &c.endpoint == endpoint)
                .map_or_else(
                    || UNCONFIGURED_COMPAT_ID.to_owned(),
                    |c| format!("{COMPAT_PREFIX}{}", c.name),
                ),
            AgentProvider::Cli { .. } => "cli".to_owned(),
        }
    }

    /// Inverse of [`Self::provider_id`] for registry ids.
    pub fn provider_for(&self, id: &str) -> Result<AgentProvider, HubError> {
        match id {
            anthropic::ID => Ok(AgentProvider::Anthropic),
            openai_compat::OPENAI_ID => Ok(AgentProvider::OpenAi),
            openai_compat::DEEPSEEK_ID => Ok(AgentProvider::DeepSeek),
            gemini::ID => Ok(AgentProvider::Gemini),
            _ => id
                .strip_prefix(COMPAT_PREFIX)
                .and_then(|name| self.compat.iter().find(|c| c.name == name))
                .map(|c| AgentProvider::OpenAiCompatible {
                    endpoint: c.endpoint.clone(),
                })
                .ok_or_else(|| HubError::UnknownProvider(id.to_owned())),
        }
    }

    fn model_info(&self, id: &str) -> ModelInfo {
        ModelInfo {
            id: id.to_owned(),
            label: id.to_owned(),
            context_tokens: None,
            price: self.prices.price(id),
        }
    }

    /// Models offered for a provider id (prices include workspace overrides).
    pub fn models(&self, provider_id: &str) -> Vec<ModelInfo> {
        let named = |ids: &[&str]| ids.iter().map(|m| self.model_info(m)).collect();
        match provider_id {
            anthropic::ID => anthropic::models()
                .into_iter()
                .map(|m| ModelInfo {
                    price: self.prices.price(&m.id),
                    ..m
                })
                .collect(),
            openai_compat::OPENAI_ID => named(openai_compat::OPENAI_MODELS),
            openai_compat::DEEPSEEK_ID => named(openai_compat::DEEPSEEK_MODELS),
            gemini::ID => named(gemini::MODELS),
            _ => provider_id
                .strip_prefix(COMPAT_PREFIX)
                .and_then(|n| self.compat.iter().find(|c| c.name == n))
                .map(|c| c.models.iter().map(|m| self.model_info(m)).collect())
                .unwrap_or_default(),
        }
    }

    /// Every API provider with key status (blocking: queries the keystore).
    pub fn providers(&self) -> Vec<ProviderStatus> {
        let builtin = [
            (anthropic::ID, "Anthropic"),
            (openai_compat::OPENAI_ID, "OpenAI"),
            (openai_compat::DEEPSEEK_ID, "DeepSeek"),
            (gemini::ID, "Google Gemini"),
        ];
        let compat = self
            .compat
            .iter()
            .map(|c| (format!("{COMPAT_PREFIX}{}", c.name), c.name.clone()));
        builtin
            .iter()
            .map(|(id, label)| ((*id).to_owned(), (*label).to_owned()))
            .chain(compat)
            .filter_map(|(id, label)| {
                let provider = self.provider_for(&id).ok()?;
                Some(ProviderStatus {
                    has_key: self.keystore.has(&id).unwrap_or(false),
                    needs_key: provider.needs_api_key(),
                    models: self.models(&id),
                    id,
                    label,
                    provider,
                })
            })
            .collect()
    }

    /// Creates and persists a new session (blocking).
    pub fn create_session(&self, req: AgentSessionCreate) -> Result<AgentSession, HubError> {
        let provider = self.provider_for(&req.provider_id)?;
        let model = req.model.trim();
        if model.is_empty() || model.len() > 128 || model.chars().any(char::is_whitespace) {
            return Err(HubError::InvalidModel(req.model));
        }
        let now = now_ms();
        let session = AgentSession {
            id: new_session_id(now),
            workspace: self.workspace.clone(),
            provider,
            model: model.to_owned(),
            title: None,
            context: Vec::new(),
            usage: TokenUsage::default(),
            started_at: now,
        };
        self.sessions.create(&session)?;
        Ok(session)
    }

    /// Renames a session (blocking).
    pub fn rename_session(&self, id: &SessionId, title: &str) -> Result<AgentSession, HubError> {
        if self.in_flight.lock().contains(id) {
            return Err(HubError::Busy(id.to_string()));
        }
        Ok(self.sessions.rename(id, title)?)
    }

    /// Deletes a session (blocking); fails if a turn is currently in flight for it.
    pub fn delete_session(&self, id: &SessionId) -> Result<bool, HubError> {
        if self.in_flight.lock().contains(id) {
            return Err(HubError::Busy(id.to_string()));
        }
        Ok(self.sessions.delete(id)?)
    }

    /// Session list, newest first (blocking).
    pub fn list_sessions(&self) -> Result<Vec<AgentSessionSummary>, HubError> {
        Ok(self.sessions.list(|p| self.provider_id(p))?)
    }

    /// Full transcript (blocking).
    pub fn load_session(&self, id: &SessionId) -> Result<AgentTranscript, HubError> {
        Ok(self.sessions.load(id)?)
    }

    /// Usage/cost summary from the ledger (blocking).
    pub fn ledger_summary(&self, since: Option<UnixMillis>) -> Result<LedgerSummary, HubError> {
        Ok(self.ledger.summary(since)?)
    }

    /// Pre-send estimate for a session's next request (blocking).
    pub fn estimate(
        &self,
        session: &SessionId,
        chips: &[ContextChip],
        draft: &str,
    ) -> Result<ContextEstimate, HubError> {
        let t = self.sessions.load(session)?;
        let pid = self.provider_id(&t.session.provider);
        let rules = self.rules.read().clone();
        let price = self.prices.price(&t.session.model);
        Ok(ContextComposer::new(self.source.as_ref()).estimate(
            &rules,
            chips,
            &t.messages,
            draft,
            &pid,
            price.as_ref(),
        )?)
    }

    fn adapter_for(
        &self,
        provider: &AgentProvider,
        provider_id: &str,
        key: Option<Secret>,
    ) -> Result<Box<dyn AgentAdapter>, HubError> {
        let need = |key: Option<Secret>| {
            key.ok_or_else(|| HubError::Agent(AgentError::MissingKey(provider_id.to_owned())))
        };
        let base = |o: &Option<String>| o.clone();
        let c = self.client.clone();
        Ok(match provider {
            AgentProvider::Anthropic => {
                let a = Anthropic::new(c, need(key)?);
                Box::new(match base(&self.base_urls.anthropic) {
                    Some(u) => a.with_base_url(u),
                    None => a,
                })
            }
            AgentProvider::OpenAi => {
                let a = OpenAiCompat::openai(c, need(key)?);
                Box::new(match base(&self.base_urls.openai) {
                    Some(u) => a.with_base_url(u),
                    None => a,
                })
            }
            AgentProvider::DeepSeek => {
                let a = OpenAiCompat::deepseek(c, need(key)?);
                Box::new(match base(&self.base_urls.deepseek) {
                    Some(u) => a.with_base_url(u),
                    None => a,
                })
            }
            AgentProvider::Gemini => {
                let a = Gemini::new(c, need(key)?);
                Box::new(match base(&self.base_urls.gemini) {
                    Some(u) => a.with_base_url(u),
                    None => a,
                })
            }
            AgentProvider::OpenAiCompatible { endpoint } => {
                let key = if provider.needs_api_key() {
                    Some(need(key)?)
                } else {
                    key
                };
                Box::new(OpenAiCompat::new(provider_id, c, endpoint.clone(), key))
            }
            AgentProvider::Cli { .. } => {
                return Err(HubError::UnknownProvider(provider_id.to_owned()));
            }
        })
    }

    fn begin(&self, id: &SessionId) -> Result<InFlight<'_>, HubError> {
        if !self.in_flight.lock().insert(id.clone()) {
            return Err(HubError::Busy(id.to_string()));
        }
        Ok(InFlight {
            set: &self.in_flight,
            id: id.clone(),
        })
    }

    /// Runs one turn: composes pinned context, persists the user message, streams the reply
    /// (events carry costs), then persists the assistant message, ledger row and session
    /// usage. One turn per session at a time; a second call returns `HubError::Busy`.
    pub async fn send(
        &self,
        session: &SessionId,
        text: String,
        chips: Vec<ContextChip>,
        events: mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<CompletedTurn, HubError> {
        let _guard = self.begin(session)?;
        let store = Arc::clone(&self.sessions);
        let id = session.clone();
        let mut transcript = blocking(move || store.load(&id)).await??;
        let provider = transcript.session.provider.clone();
        let pid = self.provider_id(&provider);

        let keystore = Arc::clone(&self.keystore);
        let key_id = pid.clone();
        let key = blocking(move || keystore.get(&key_id)).await??;
        let adapter = self.adapter_for(&provider, &pid, key)?;

        let source = Arc::clone(&self.source);
        let rules = self.rules.read().clone();
        let composed =
            blocking(move || ContextComposer::new(source.as_ref()).compose(&rules, &chips))
                .await??;

        let user = ChatMessage {
            role: ChatRole::User,
            text,
            native: None,
            at: now_ms(),
        };
        let store = Arc::clone(&self.sessions);
        let (id, msg) = (session.clone(), user.clone());
        blocking(move || store.append(&id, &msg)).await??;
        transcript.messages.push(user);

        let model = transcript.session.model.clone();
        let price = self.prices.price(&model);
        let request = PreparedRequest {
            model: model.clone(),
            system: composed.system,
            messages: transcript.messages,
            max_tokens: 0,
            effort: None,
        };
        let (tx, mut rx) = mpsc::channel(64);
        let forward = async {
            while let Some(ev) = rx.recv().await {
                // A dropped UI receiver must not abort the turn.
                let _ = events.send(with_cost(ev, price.as_ref())).await;
            }
        };
        let (result, ()) = tokio::join!(adapter.stream(request, tx, cancel), forward);
        let mut turn = result?;
        turn.usage.cost_micro_usd = price.map_or(0, |p| cost_micro_usd(&turn.usage, &p));

        let mut header = transcript.session;
        header.usage.add(&turn.usage);
        header.context = composed.chips;
        let entry = LedgerEntry {
            at: now_ms(),
            session: session.clone(),
            provider: pid,
            model,
            usage: turn.usage,
        };
        let (store, ledger) = (Arc::clone(&self.sessions), Arc::clone(&self.ledger));
        let assistant = turn.message.clone();
        blocking(move || -> Result<(), HubError> {
            store.append(&header.id, &assistant)?;
            ledger.append(&entry)?;
            store.update_session(&header)?;
            Ok(())
        })
        .await??;
        Ok(turn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::tests::{MapSource, chip};
    use crate::keystore::InMemoryStore;
    use crate::testkit::{Reply, drain, serve};
    use core_domain::{EntityRef, StopReason};
    use std::time::Duration;

    const TURN: &str = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":1000,\"cache_creation_input_tokens\":2000,\"cache_read_input_tokens\":0,\"output_tokens\":1}}}\n\n\
event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\",\"signature\":\"\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"hm\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"SIG\"}}\n\n\
event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Answer\"}}\n\n\
event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":500}}\n\n\
event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

    fn source() -> Arc<MapSource> {
        let mut s = MapSource::default();
        s.0.insert("run:r1".into(), "loss 0.12 at step 5000".into());
        Arc::new(s)
    }

    fn hub(root: &Path, keys: &[(&str, &str)], anthropic_url: Option<String>) -> AgentHub {
        let store = InMemoryStore::new();
        for (id, k) in keys {
            store.set(id, &Secret::new(*k)).expect("set");
        }
        AgentHub::open(
            root,
            "ws".parse().expect("id"),
            AgentRules {
                system_prompt: Some("Workspace rule.".into()),
                ..AgentRules::default()
            },
            Arc::new(store),
            source(),
        )
        .expect("open")
        .with_base_urls(BaseUrls {
            anthropic: anthropic_url,
            ..BaseUrls::default()
        })
    }

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
        std::fs::write(p, text).expect("write");
    }

    #[test]
    fn compat_config_parsing() {
        let c = parse_compat(
            "[[compat]]\nname = \"ollama\"\nendpoint = \"http://localhost:11434/v1\"\nmodels = [\"llama3\"]\n",
        )
        .expect("parse");
        assert_eq!(c[0].models, vec!["llama3"]);
        assert!(parse_compat("[[compat]]\nname = \"a b\"\nendpoint = \"http://x\"\n").is_err());
        assert!(parse_compat("[[compat]]\nname = \"a\"\nendpoint = \"file:///x\"\n").is_err());
        assert!(parse_compat("[[compat]]\nname = \"a\"\nendpoint = \"http://x\"\n[[compat]]\nname = \"a\"\nendpoint = \"http://y\"\n").is_err());
        let dir = tempfile::tempdir().expect("tmp");
        assert!(load_compat(dir.path()).expect("load").is_empty());
    }

    #[test]
    fn provider_registry() {
        let dir = tempfile::tempdir().expect("tmp");
        write(
            dir.path(),
            PROVIDERS_FILE,
            "[[compat]]\nname = \"ollama\"\nendpoint = \"http://localhost:11434/v1\"\nmodels = [\"llama3\"]\n\n[[compat]]\nname = \"router\"\nendpoint = \"https://openrouter.ai/api/v1\"\n",
        );
        write(
            dir.path(),
            crate::pricing::PRICING_FILE,
            "[models.\"gpt-5\"]\ninput = 1.25\noutput = 10.0\n",
        );
        let h = hub(dir.path(), &[("anthropic", "k")], None);
        let ps = h.providers();
        let ids: Vec<_> = ps.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "anthropic",
                "openai",
                "deepseek",
                "gemini",
                "compat:ollama",
                "compat:router"
            ]
        );
        assert!(ps[0].has_key && ps[0].needs_key && ps[0].models.len() == 5);
        assert!(!ps[1].has_key);
        assert_eq!(ps[1].models[0].price.map(|p| p.input), Some(1_250_000));
        assert_eq!(ps[1].models[1].price, None);
        assert!(!ps[4].needs_key && ps[4].models[0].id == "llama3");
        assert!(ps[5].needs_key && ps[5].models.is_empty());
        assert_eq!(h.compat_endpoints().len(), 2);
        let p = h.provider_for("compat:ollama").expect("known");
        assert_eq!(h.provider_id(&p), "compat:ollama");
        assert_eq!(
            h.provider_id(&AgentProvider::OpenAiCompatible {
                endpoint: "http://gone".into()
            }),
            UNCONFIGURED_COMPAT_ID
        );
        assert!(matches!(
            h.provider_for("compat:nope"),
            Err(HubError::UnknownProvider(_))
        ));
        assert_eq!(h.models("nope"), vec![]);
        assert!(format!("{h:?}").contains("ollama"));
    }

    #[test]
    fn create_list_estimate() {
        let dir = tempfile::tempdir().expect("tmp");
        let h = hub(dir.path(), &[], None);
        assert!(matches!(
            h.create_session(AgentSessionCreate {
                provider_id: "x".into(),
                model: "m".into()
            }),
            Err(HubError::UnknownProvider(_))
        ));
        assert!(matches!(
            h.create_session(AgentSessionCreate {
                provider_id: "openai".into(),
                model: "a b".into()
            }),
            Err(HubError::InvalidModel(_))
        ));
        let s = h
            .create_session(AgentSessionCreate {
                provider_id: "anthropic".into(),
                model: "claude-opus-5-5".into(),
            })
            .expect("create");
        assert!(s.id.as_str().starts_with("s-"));
        assert_eq!(s.workspace.as_str(), "ws");
        let list = h.list_sessions().expect("list");
        assert_eq!((list.len(), list[0].provider_id.as_str()), (1, "anthropic"));
        assert_eq!(h.load_session(&s.id).expect("load").messages.len(), 0);
        let chips = vec![chip(
            EntityRef::Run {
                id: "r1".parse().expect("id"),
            },
            "r1",
        )];
        let e = h
            .estimate(&s.id, &chips, "what is the loss?")
            .expect("estimate");
        assert!(e.input_tokens > 0 && e.cost_micro_usd.is_some() && e.chips[0].est_tokens > 0);
        assert_eq!(h.ledger_summary(None).expect("sum").rows.len(), 0);
        h.set_rules(AgentRules::default());
        let renamed = h.rename_session(&s.id, "Loss check").expect("rename");
        assert_eq!(renamed.title.as_deref(), Some("Loss check"));
        assert!(h.delete_session(&s.id).expect("delete"));
        assert_eq!(h.list_sessions().expect("list").len(), 0);
    }

    #[tokio::test]
    async fn two_turns_persist_replay_and_bill() {
        let fx = serve(vec![Reply::sse(TURN), Reply::sse(TURN)]).await;
        let dir = tempfile::tempdir().expect("tmp");
        let h = hub(dir.path(), &[("anthropic", "sk-ant")], Some(fx.url.clone()));
        let s = h
            .create_session(AgentSessionCreate {
                provider_id: "anthropic".into(),
                model: "claude-opus-5-5".into(),
            })
            .expect("create");
        let chips = vec![chip(
            EntityRef::Run {
                id: "r1".parse().expect("id"),
            },
            "r1",
        )];
        let (tx, mut rx) = mpsc::channel(256);
        let t1 = h
            .send(
                &s.id,
                "q1".into(),
                chips.clone(),
                tx.clone(),
                CancellationToken::new(),
            )
            .await
            .expect("turn 1");
        // 1000 in * 4 + 2000 write * 5 + 500 out * 20 = 24_000 micro-USD.
        assert_eq!(t1.usage.cost_micro_usd, 24_000);
        assert_eq!(
            (t1.message.text.as_str(), t1.stop_reason),
            ("Answer", StopReason::EndTurn)
        );
        let evs = drain(&mut rx);
        assert!(evs.iter().any(
            |e| matches!(e, AgentEvent::Completed { usage, .. } if usage.cost_micro_usd == 24_000)
        ));
        assert!(evs.iter().any(|e| matches!(e, AgentEvent::Usage { usage } if usage.output == 500 && usage.cost_micro_usd == 24_000)));

        h.send(&s.id, "q2".into(), chips, tx, CancellationToken::new())
            .await
            .expect("turn 2");
        let reqs = fx.captured();
        let body = reqs[1].json();
        assert_eq!(body["messages"].as_array().map(Vec::len), Some(3));
        assert_eq!(
            body["messages"][1]["content"],
            serde_json::json!([{"type":"thinking","thinking":"hm","signature":"SIG"},{"type":"text","text":"Answer"}])
        );
        assert_eq!(
            body["messages"][2],
            serde_json::json!({"role":"user","content":"q2"})
        );
        let system = body["system"].as_array().expect("system");
        assert!(
            system[0]["text"]
                .as_str()
                .expect("text")
                .starts_with("Workspace rule.")
        );
        assert!(
            system[1]["text"]
                .as_str()
                .expect("text")
                .contains("loss 0.12")
        );
        assert_eq!(system[1]["cache_control"]["type"], "ephemeral");
        assert_eq!(reqs[0].header("x-api-key"), Some("sk-ant"));

        let t = h.load_session(&s.id).expect("load");
        assert_eq!(t.messages.len(), 4);
        assert_eq!(t.session.usage.cost_micro_usd, 48_000);
        assert_eq!(t.session.context[0].label, "r1");
        assert!(t.session.context[0].est_tokens > 0);
        let sum = h.ledger_summary(None).expect("sum");
        assert_eq!(
            (sum.rows[0].requests, sum.total.cost_micro_usd),
            (2, 48_000)
        );
        assert_eq!(h.list_sessions().expect("list")[0].title, "q1");
    }

    #[tokio::test]
    async fn one_turn_in_flight_per_session_and_missing_key() {
        let first = &TURN[..TURN.find("event: content_block_start").expect("pos")];
        let fx = serve(vec![Reply::slow(first, TURN, Duration::from_millis(400))]).await;
        let dir = tempfile::tempdir().expect("tmp");
        let h = hub(dir.path(), &[("anthropic", "k")], Some(fx.url.clone()));
        let s = h
            .create_session(AgentSessionCreate {
                provider_id: "anthropic".into(),
                model: "claude-opus-5-5".into(),
            })
            .expect("create");
        let (tx, _rx) = mpsc::channel(256);
        let (a, b) = tokio::join!(
            h.send(
                &s.id,
                "slow".into(),
                vec![],
                tx.clone(),
                CancellationToken::new()
            ),
            async {
                tokio::time::sleep(Duration::from_millis(100)).await;
                h.send(
                    &s.id,
                    "again".into(),
                    vec![],
                    tx.clone(),
                    CancellationToken::new(),
                )
                .await
            }
        );
        assert!(a.is_ok(), "{a:?}");
        assert!(matches!(b, Err(HubError::Busy(_))), "{b:?}");
        let ipc: IpcError = HubError::Busy("s".into()).into();
        assert_eq!(ipc.code, IpcErrorCode::Conflict);

        let g = h
            .create_session(AgentSessionCreate {
                provider_id: "gemini".into(),
                model: "gemini-2.5-pro".into(),
            })
            .expect("create");
        let e = h
            .send(&g.id, "x".into(), vec![], tx, CancellationToken::new())
            .await;
        assert_eq!(
            e.err(),
            Some(HubError::Agent(AgentError::MissingKey("gemini".into())))
        );
        // A turn that could not start persists nothing.
        assert_eq!(h.load_session(&g.id).expect("load").messages.len(), 0);
    }
}
