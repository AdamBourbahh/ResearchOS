# CLAUDE.md - ResearchOS

Local-first Tauri v2 desktop app: Rust core does all compute/I/O, React UI only renders.
Blueprint: `docs/ARCHITECTURE.md`. Binary protocol: `docs/ipc-binary.md`. Progress: `STATE.md`.

## Workflow rules
- One roadmap phase at a time. End of phase = `verifier` subagent runs `phase-gate`, update
  `STATE.md` (<= 40 lines), commit, **STOP for user approval**.
- No stubs, `todo!()`, placeholder screens or dead code. Crates join the workspace only in the
  phase that implements them.
- TDD (Superpowers `test-driven-development`), `systematic-debugging` for failures,
  `verification-before-completion` before claiming done, `using-git-worktrees` for parallel
  subagents touching overlapping areas. Skip Superpowers `brainstorming`: the spec is locked.
- Output style: no greetings or recaps; specs, decisions, edits, verification summaries.

## Agents (`.claude/agents/`) and skills (`.claude/skills/`)
- `rust-core-engineer` - `crates/**`, `src-tauri/**`, `schema/**`.
- `thin-ui-engineer` - `apps/desktop/**` except `src/bindings/`; must use `frontend-design`.
- `verifier` - runs checks only, returns <= 20-line pass/fail summary.
- Spawn only for noisy or genuinely parallel work; trivial edits stay in the root thread.
- Project skills: `ipc-contract-sync` (any Rust<->TS change), `rust-perf-guardrails` (any Rust
  code), `phase-gate` (end of phase). External: `tauri` (v2 APIs), `frontend-design`, `pdf`.

## Commands (PowerShell, repo root)
```powershell
$env:Path = "$HOME\.cargo\bin;" + $env:Path      # if cargo is not found in this shell
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                            # also regenerates TS bindings
cargo test -p core-domain                         # bindings only -> apps/desktop/src/bindings
pnpm -C apps/desktop tsc --noEmit                 # from Phase 1
pnpm -C apps/desktop tauri dev                    # from Phase 1
```

## Crate boundaries
`core-domain <- core-parse <- core-storage <- {core-lab, core-agents, core-learning} <- src-tauri`
- `core-domain`: types + invariants only (serde, thiserror, ts-rs). No I/O.
- No `tauri` dependency below `src-tauri`. Commands are thin wrappers returning `Result<T, IpcError>`.

## IPC rules
- Single `generate_handler![]`. DTOs come from `core-domain` with `#[derive(TS)] #[ts(export)]`;
  export dir is set by `TS_RS_EXPORT_DIR` in `.cargo/config.toml`. Never hand-edit bindings.
- i64/u64 fields read by the UI: `#[ts(type = "number")]`. Validated newtypes: manual
  `Deserialize` (ts-rs ignores serde `try_from`/`transparent`).
- Numeric series: binary `tauri::ipc::Response` only, down-sampled in Rust (LTTB <= 8192 pts).
- Streams: `tauri::ipc::Channel`. CPU/FS work: `spawn_blocking` / rayon, never on tokio workers.

## Storage invariants
- Plain files are the source of truth; SQLite (`schema/schema.sql`, WAL, FTS5) is a cache
  rebuilt when `user_version != core_domain::SCHEMA_VERSION`. Bump both together.
- User state that must survive a cache rebuild (FSRS reviews, cost ledger) lives in
  append-only `.researchos/**.jsonl`.

## UX invariants
Dark default + light; dense IDE look; `tabular-nums` monospace for metrics/tables;
keyboard-first (everything reachable from Ctrl/Cmd+K); virtualized lists; Canvas/WebGL charts.

## Windows notes
- Rust MSVC toolchain + VS 2022 Build Tools (VCTools) are installed; WebView2 present.
- Files are LF (`.gitattributes`). pnpm 12 via corepack.
