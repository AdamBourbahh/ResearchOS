# HANDOFF - binder phases 9-12

Detailed per-phase record (STATE.md stays the <= 40-line summary). Linux build env for this
machine: `export PATH=$HOME/.cargo/bin:$PATH R=$HOME/.local/tauri-sysroot/root
PKG_CONFIG_PATH=$R/usr/lib/x86_64-linux-gnu/pkgconfig:$R/usr/share/pkgconfig
LIBRARY_PATH=$R/usr/lib/x86_64-linux-gnu`.

## Phase 9 - Gemini Notebook bridge and agent context

Files
- `crates/core-notebooklm/` (new crate, joins the workspace): `runner.rs` (tracked child
  processes, `Children::kill_all`), `nlm.rs` (typed `nlm` 0.16.10 wrapper; fixtures in
  `fixtures/` captured from real runs), `binding.rs` (`.researchos/notebooklm.json`,
  SHA-256 `HashCache`, `statuses`, `sync`), `agent_context.rs` (extractor + manifest).
- `crates/core-domain/src/notebooklm.rs` (DTOs), `error.rs` (`IpcErrorCode::AuthExpired`).
- `crates/core-agents/src/cli/templates.rs`: `resolve_program` also searches
  `user_bin_dirs()` (`~/.local/bin`, `~/.cargo/bin`, Homebrew, snap...).
- `crates/core-storage`: `notebook_preview` public; `.stignore` gains
  `(?d)**/.researchos/agent_context` (appended to existing user files).
- `src-tauri/src/notebooklm.rs` (13 `nlm_*` commands), `state.rs` (`ContextWorker`,
  `NotebookLmState`, `AppState::shutdown` on `RunEvent::Exit`), `lib.rs`, `build.rs`,
  `capabilities/default.json`.
- UI: `ipc/notebooklm.ts`, `stores/notebooklm.ts`, `lib/notebooklm.ts`,
  `components/notebooklm/{AuthBanner,NotebookLmSettings}.tsx`, Files badges + "Sync to
  Gemini Notebook" action, Settings "Gemini Notebook" section.

Decisions
- `nlm` is resolved on every call (installable while the app runs); missing -> `notInstalled`.
- NotebookLM rejects `.tex`/`.ipynb`: uploaded as `<name>.md` conversions (notebooks via the
  base64-free extract). Changed files upload first, then delete their old source.
- Expired login = `IpcErrorCode::AuthExpired`; `reportError` routes it to the banner.
- Agent context: rebuilt when a workspace opens, refreshed from watcher batches on one
  thread per workspace; the watcher ignores `.researchos/`, so extracts never loop.

Verification: fmt, clippy -D warnings, Rust 773 passed (+1 live `nlm` test with
`--ignored`), UI 450 passed, tsc, Vite build, anti-hardcode `rg` scan clean.
Next: Phase 10 entry point `crates/core-agents` (remove API chat) + new Assistant panel.
