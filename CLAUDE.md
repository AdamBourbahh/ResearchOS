# CLAUDE.md - ALL-IN-ONE (codename ResearchOS)

Local-first Tauri v2 desktop app: Rust core does all compute/I/O, React UI only renders.
Product name ALL-IN-ONE (identifier `app.allinone.desktop`, binaries `all-in-one` and
`all-in-one-mcp`); crate names, the `.researchos/` workspace folder, `RESEARCHOS_*` env vars
and the keyring service keep the codename on purpose (renaming them would orphan user data).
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
pnpm -C apps/desktop tsc                          # UI type-check
pnpm -C apps/desktop test --run                   # UI unit/component tests (Vitest)
pnpm tauri dev                                    # run the app (repo root; starts Vite)
pnpm tauri build --no-bundle                      # release exe -> target/release/all-in-one.exe
cargo run --release -p core-storage --example search_bench   # search p50/p95/p99 on 50k notes
pwsh scripts/perf-probe.ps1 -Workspace <folder>   # cold start + idle RAM on the release exe
pwsh scripts/e2e/run.ps1                          # real-app E2E over CDP (editor, links, graph, byte-exact saves)
```
- E2E typing: drive newlines with an Enter key event, not `Input.insertText("\n...")` (CDP
  insertText of a newline is read from the DOM and can merge lines - not real typing).
- Editor rule: no `block: true` CodeMirror widgets (they caused DOM-read newline loss);
  render block-looking widgets inline with `display:block`.
- Build the app ONLY through the Tauri CLI. Plain `cargo build -p all-in-one` lacks the
  `custom-protocol` feature, so the exe loads the dev URL and never reports first paint.
- `all-in-one.exe <folder>` opens that workspace at startup (off the main thread).
- `RESEARCHOS_TRACE_STARTUP=1` prints startup phase marks; `RESEARCHOS_EXIT_AFTER_READY=1`
  exits after first paint (used by perf-probe).
- UI debugging in the real WebView2: launch with
  `$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9333"` and attach over CDP.

## Crate boundaries
`core-domain <- core-parse <- core-storage <- {core-lab, core-agents, core-learning} <- src-tauri`; `core-domain <- core-literature` (arXiv/Crossref HTTP) `<- src-tauri`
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

## Library & sync invariants
- Every workspace and the Inbox live directly in the library folder (`~/ALL-IN-ONE` by default,
  `library.json` in app data). Sync is external (Syncthing/Nextcloud/Dropbox) on that folder.
- Workspace caches live per device in `<app cache>/workspaces/<workspace id>/`
  (`core_storage::cache::set_cache_base`, passed to the MCP server as `--cache-base`); never
  put device-local state inside a workspace.
- `rename.rs` moves `app.researchos.desktop` data dirs to the new identifier before startup.

## UX invariants
Dark default + light; dense IDE look; `tabular-nums` monospace for metrics/tables;
keyboard-first (everything reachable from Ctrl/Cmd+K); virtualized lists; Canvas/WebGL charts.

## Windows notes
- Rust MSVC toolchain + VS 2022 Build Tools (VCTools) are installed; WebView2 present.
- Files are LF (`.gitattributes`). pnpm 12 via corepack.
- Tauri is pinned to 2.12.x (`tauri ~2.12.7`, `tauri-build ~2.7`, `@tauri-apps/api` 2.12.5,
  CLI 2.12.6): tauri 2.13.0 moved to gtk 0.19 while `tauri-plugin-dialog` 2.8.4 still needs
  gtk 0.18 (resolver conflict, even on Windows). Bump all together once the plugins catch up.
- Two npm packages: repo root (Tauri CLI only) and `apps/desktop` (own lockfile).

## Linux notes
- Needs `libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev
  libssl-dev patchelf file rpm`. `pnpm tauri build` merges `src-tauri/tauri.linux.conf.json`
  and writes `.deb`, `.rpm` and AppImage under `target/release/bundle/`, with
  `all-in-one-mcp` installed next to `all-in-one` in `/usr/bin`.
- Pushing a `v*` tag runs `.github/workflows/release-linux.yml`, which attaches the three
  packages to the GitHub release.
