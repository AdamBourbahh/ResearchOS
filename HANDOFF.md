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

## Phase 10 - Workspace Assistant (replaces the API-key chat)

Files
- Removed: `core-agents/src/{adapter,http,hub,keystore,ledger,pricing,sse,tokens,testkit,
  sessions}.rs`, `providers/`; `agent_*` commands; UI `ChatView`, `KeyForm`, `LedgerView`,
  `SessionRail`, `Telemetry`, `Composer`, `stores/agent.ts`; API DTOs (`AgentProvider`,
  `AgentSession`, `ProviderStatus`, `LedgerSummary`, ...). Deps dropped: reqwest, keyring,
  tiktoken-rs, zeroize, tokio(-util). Ledger files on disk are left untouched.
- `core-agents`: `assistant.rs` (history `.researchos/agents/assistant.jsonl`, prompt
  composition), `context.rs` (char-capped `<context>` blocks), built-in templates
  `claude-verifier` (plan mode, Edit/Write/NotebookEdit/Bash denied), `claude-editor`
  (acceptEdits), `agy` (terminal only).
- `core-notebooklm/src/citation.rs`: cited text -> PDF page / notebook cell / text line.
- `src-tauri/src/assistant.rs` (8 `assistant_*` commands); `agents.rs` keeps CLI, MCP and
  `WorkspaceContextSource`; `prepare_cli_mcp_config(.., with_notebooklm)` adds
  `notebooklm-mcp` only for Verifier/Editor runs of linked workspaces.
- UI: `components/assistant/AssistantPanel.tsx` (right panel, Ctrl+Shift+A / TopBar
  "Assistant"): NotebookLM mode (sources drawer + "Sync Selected Files", Studio, citation
  chips), Verifier/Editor (trust, pinned chips, streaming, Stop), Terminal tab (XTermView
  with `initialInput`). `DiffDialog` + `lib/lineDiff.ts`; NoteEditor "Updated by agent (View
  diff / Undo)" and "View diff / merge" on conflicts. PDF panes accept a start `page`.

Decisions
- Claude Code flags verified on 2.1.332 (live smoke: plan-mode run returned `OK`).
- `agy` is not installed and its headless flags are unverified: the assistant composes the
  prompt and types it into an interactive `agy` PTY instead of guessing flags.
- Conversation continuity: earlier turns of the same mode are replayed in the prompt
  (history is per workspace, so switching subjects never mixes them).

Verification: fmt, clippy -D warnings, Rust 715 passed (API-chat tests removed), UI 438
passed, tsc, Vite build, anti-hardcode scan clean.
Next: Phase 11 entry point - `jupyter-zmq-client` compile spike, then `crates/core-notebooks`.

## Phase 11 - Executable Jupyter notebooks

Files
- `crates/core-notebooks/` (new): `nbformat.rs` (lossless JSON editing, ids added on open,
  nbformat formatting: sorted keys, 1-space indent), `kernel.rs` (`Kernels` registry, one
  kernel per notebook, `KernelHandle` kills on drop), `jupyter.rs` (ipykernel over ZeroMQ via
  `jupyter-zmq-client` 3.0.1 + `jupyter-protocol` 2.0.4 on a per-kernel Tokio runtime;
  interrupt via control `interrupt_request`), `bridge.rs` + `assets/kernel_bridge.py`
  (stdlib-only NDJSON worker; real SIGINT on POSIX), `envs.rs` (workspace `.venv`/`venv`,
  `conda info --envs --json`, kernelspecs, PATH Python; ipykernel probe + uv install hint).
- `core-domain/src/notebooks.rs` (NbDoc/NbCell with raw nbformat outputs, PythonEnv,
  KernelInfo/State/Event); `src-tauri/src/notebooks.rs` (9 commands); kernels live in
  `Active` and stop with the workspace.
- UI (thin-ui-engineer subagent): `lib/notebook/{outputs,model}.ts`, `components/notebook/
  NotebookView.tsx` (env picker, kernel controls, CodeMirror Python cells, Shift+Enter,
  ANSI/HTML-sanitized/PNG/SVG/LaTeX outputs, autosave + conflict banner, "Fix Cell with Agent"
  prefilling the assistant draft); `.ipynb` opens there from Files/citations.

Decisions: `runtimelib` is deprecated (re-exports `jupyter-zmq-client`), which compiles with
Tokio 1.54. Without ipykernel the bridge runs cells, so notebooks work on this machine's bare
python3; envs are picked from the discovered list only (no arbitrary programs).

## Phase 12 - Binder modules

- Parquet: `core-lab/src/convert.rs` (Parquet<->CSV, arrow-csv type inference); Data's
  Open dialog accepts `.parquet` (opens a CSV copy), "Export Parquet" in the sheet.
- PDFs: `core-storage/src/pdf_notes.rs` (`<name>.notes.md` with `## p. N` + quotes),
  `src-tauri/src/binder.rs` (`pdf_notes_open/add`, `pdf_page_image`); file PDF panes get
  "Open notes" (split pane), "Add to notes" for selections, and "Transcribe page to
  LaTeX/Markdown" (page PNG saved under agent_context/pages, Editor-mode draft).
- Folder views: Files pane "Table" / "Kanban" render the folder's notes by front matter
  (`NoteViews` with a fixed folder).

Verification (phases 11-12): fmt, check, clippy -D warnings, Rust 737 passed + live
ipykernel test passed (`RESEARCHOS_TEST_IPYKERNEL_PYTHON`), UI 492 passed, tsc, Vite build,
frozen lockfile, anti-hardcode scan clean (expects only in tests).
Not run here: `pnpm tauri build`, perf-probe, CDP E2E (Windows/WebView2), `agy` (missing).
