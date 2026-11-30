---
name: ipc-contract-sync
description: Exact procedure for adding or changing a Tauri v2 command or DTO in ResearchOS - Rust DTO with ts-rs, single generate_handler!, binary tauri::ipc::Response for numeric series, capabilities, TS bindings regen and tsc check. Use for ANY change that crosses the Rust/TS boundary.
---

# IPC contract sync

The Rust side owns the contract. TS types are generated, never hand-written.

## Where things live
- DTOs / domain types: `crates/core-domain/src/**` (pure, no tauri dep).
- Commands: `src-tauri/src/commands/<area>.rs` (thin: validate -> call crate -> map error).
- Registration: `src-tauri/src/lib.rs` - exactly ONE `.invoke_handler(tauri::generate_handler![...])`.
  A second `invoke_handler` silently replaces the first.
- Permissions: `src-tauri/capabilities/default.json` (+ `permissions/*.toml` for app commands).
- Generated TS: `apps/desktop/src/bindings/*.ts` (committed). UI wrappers: `apps/desktop/src/ipc/*.ts`.
- Binary format: `docs/ipc-binary.md` (the only allowed format for numeric series).

## Procedure (do all steps, in order)
1. **Type first (TDD).** Add/modify the struct or enum in `core-domain` with
   ```rust
   #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
   #[serde(rename_all = "camelCase")]
   #[ts(export)]   // dir comes from TS_RS_EXPORT_DIR in .cargo/config.toml - no export_to
   ```
   - ts-rs ignores serde `try_from`/`into`/`transparent`; validated newtypes use a manual
     `Deserialize` impl (see `core-domain/src/ids.rs`).
   - `u64`/`i64` fields that the UI reads as numbers: add `#[ts(type = "number")]`
     (values must stay < 2^53; timestamps are unix ms so they do).
   - Enums with data: `#[serde(tag = "type", rename_all = "camelCase")]` (TS discriminated union).
   - Write a serde round-trip test before using it.
2. **Regenerate bindings:** `cargo test -p core-domain` (ts-rs exports during tests).
   Commit the changed `.ts` files together with the Rust change.
3. **Command signature.**
   - JSON result: `#[tauri::command] async fn x(state: State<'_, AppState>, args: XArgs) -> Result<XDto, IpcError>`.
   - `IpcError` is a serializable enum in core-domain (`code` + `message`), never `String`/`anyhow` across IPC.
   - Numeric series / anything > ~64 KB: return `tauri::ipc::Response::new(bytes)` where `bytes`
     follows `docs/ipc-binary.md`. Never serialise `Vec<f32>` as JSON.
   - Streams (agent tokens, ingest progress): `tauri::ipc::Channel<T>` argument, not global events.
   - CPU/FS work inside the command: `tokio::task::spawn_blocking` or rayon (see rust-perf-guardrails).
4. **Register** the fn in the single `generate_handler![...]` (keep alphabetical per area).
5. **Capabilities.** App commands need an allow entry; plugin APIs need a permission with the
   narrowest scope (fs: path scopes, never `**` on `$HOME`). Missing entry = runtime rejection.
6. **UI wrapper.** One typed function per command in `apps/desktop/src/ipc/<area>.ts`
   using the generated types:
   ```ts
   import { invoke } from "@tauri-apps/api/core";
   import type { Hypothesis } from "../bindings/Hypothesis";
   export const listHypotheses = () => invoke<Hypothesis[]>("list_hypotheses");
   ```
   Binary: `invoke<ArrayBuffer>(...)` then `decodeSeries(buf)` from `ipc/binary.ts`.
   Argument keys are camelCase in TS (Tauri converts to snake_case).
7. **Verify:**
   ```powershell
   cargo clippy --all-targets -- -D warnings
   cargo test --workspace
   pnpm -C apps/desktop tsc --noEmit
   ```
   `git status` must show no stray binding drift after a second `cargo test` run.

## Breaking changes
- Renaming a field = changing the contract: update every UI call site in the same commit.
- Bump `IPC_BINARY_VERSION` (core-lab) on any byte-layout change; the decoder rejects unknown versions.
