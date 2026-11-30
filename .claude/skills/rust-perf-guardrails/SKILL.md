---
name: rust-perf-guardrails
description: Hard backend performance invariants for ResearchOS Rust crates - tokio vs blocking work, SQLite WAL/prepared/FTS5, memmap2 for large logs, Rust-side LTTB before IPC, budgets. Use when writing or reviewing any code in crates/** or src-tauri/**.
---

# Rust performance guardrails

Budgets: cold start < 400 ms, idle RAM < 120 MB, search < 15 ms (p95, 50k docs),
plots 120 FPS on 1M+ point runs (UI receives <= ~4k points per series).

## Async runtime
- Never block a tokio worker. Anything that touches disk, SQLite, parsing, hashing or
  compression runs in `tokio::task::spawn_blocking` (I/O-ish) or a rayon pool (CPU-parallel).
- rayon inside spawn_blocking is fine; rayon called from an async fn directly is not.
- No `std::thread::sleep`, `std::fs`, `Mutex::lock` on contended locks inside async code.
  Use `tokio::sync` primitives only when the guard crosses an `.await`; otherwise `parking_lot`.
- Long jobs report progress through `tauri::ipc::Channel`, and are cancellable
  (`CancellationToken` or an `AtomicBool` checked per chunk).

## SQLite (core-storage)
- SQLite is a rebuildable cache; files on disk are the source of truth.
- On open: `journal_mode=WAL`, `synchronous=NORMAL`, `foreign_keys=ON`, `temp_store=MEMORY`,
  `mmap_size=268435456`, `cache_size=-16000`. Check `user_version` against `schema/schema.sql`;
  mismatch -> drop and rebuild, never migrate a cache in place.
- One writer connection (dedicated thread + channel); a small pool of read-only connections.
- Always `prepare_cached`. Batch inserts inside one transaction (>= 500 rows per tx).
- Search goes through `search_fts` (FTS5, bm25) then fuzzy re-rank of the top N in Rust
  (`nucleo-matcher`); never `LIKE '%x%'` over tables.
- Indexing runs off the UI path; the watcher debounces (`notify-debouncer-full`, 150-300 ms)
  and coalesces by path.

## Large files (core-lab, core-parse)
- Logs > 8 MB: `memmap2::Mmap` + split on newline boundaries into chunks, parse chunks with
  rayon, merge. Below 8 MB plain buffered read is faster.
- Parse numbers with `fast-float2`/`lexical` style parsers, no per-line `String` allocation.
- Parquet via `arrow`/`parquet` crates reading only needed columns.
- Keep parsed series as `Vec<f32>` columns (SoA), not `Vec<struct>`.

## Crossing IPC
- Never send more points than the plot can show: LTTB down-sample in Rust to
  `max_points` (default 2 x plot pixel width, hard cap 8192/series).
- Smoothing (EMA), bands, aggregates are computed in Rust before sending.
- Numeric payloads use the binary format in `docs/ipc-binary.md` (`tauri::ipc::Response`).
  JSON is only for small structured DTOs (< ~64 KB).
- Cache down-sampled results keyed by `(run_id, metric, max_points, smooth, file_mtime)`.

## Memory & startup
- Startup does no indexing and no FS walk before first paint: open DB, return last
  workspace, then index in background.
- Avoid holding whole files: store offsets, re-mmap on demand.
- Feature-gate heavy deps (pdf, parquet, git2) per crate; no `tokio` "full" in libs.
- Release profile: `lto = "thin"`, `codegen-units = 1`, `strip = true`, `panic = "abort"` for the app.

## Review checklist
- [ ] No blocking call in an `async fn` (grep `std::fs`, `.lock()`, `rusqlite` in async code).
- [ ] Every SQL statement uses `prepare_cached` / parameters (no string formatting of values).
- [ ] Every series command returns binary and respects `max_points`.
- [ ] Bench or test covers the hot path (criterion bench for parsers / LTTB / search).
