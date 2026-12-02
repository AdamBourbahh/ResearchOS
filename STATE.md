# STATE - ALL-IN-ONE (codename ResearchOS)

Phase **8 verified**; post-P8 **subject workspaces** implemented, awaiting review (2026-12-02)
SQLite schema v9 (unchanged) | binary IPC v1

## Done

- P0–P6 cover the workspace, search, editor, graph, Lab, Literature, Agents and MCP, and
  Study (FSRS) with capsule exports. CSV sheets and note views are in Data.
- P8 merges Locked-In: tasks under `planner/tasks/`, shared subjects, schedule and grades in
  `<library>/.shared/planner/`, focus in `.researchos/focus.jsonl`; Today aggregates all.
- Post-P8: Linux deb/rpm/AppImage + tag release; in-app viewer; library `~/ALL-IN-ONE` with
  per-device caches; renamed ALL-IN-ONE (app data migrated).
- Subject workspaces: each catalog subject gets a library workspace (`subject` in
  `workspace.toml`; created at startup and on catalog save, renames follow, removals unlink).
  Switcher groups by subject; "Open" in Subjects; `Open subject: X` in Ctrl+K.
- Library knowledge (`core_storage::library_index`): other workspaces' indexes open on demand,
  rescan in the background after 30 s. Ctrl+K searches every workspace; `[[Subject:Note]]` and
  unique plain links cross workspaces (`note_locate`), backlinks and `[[` completion too.
  Graph pane: "This workspace" (default) or "Whole library", coloured by subject.

## Verification

- Subject gate: fmt, Clippy -D warnings, Rust 736 and UI 446 tests, TypeScript, Vite build,
  bindings regenerated. 6/6 feature criteria covered by Rust/Vitest tests.
- Linux run: Rust 1.100, GTK/WebKit `-dev` in `~/.local/tauri-sysroot` (`PKG_CONFIG_PATH`,
  `LIBRARY_PATH`); `tauri build`, perf-probe and CDP E2E not run (Windows/WebView2 only).

## Measured

- First paint 329.8 ms median (P8, Windows). Search 50,000 notes p95 8.01 ms; same notes
  in 5 workspaces searched together p95 7.15 ms (<15 ms). Idle RAM 188.6 MB (> 120 MB, deferred).

## Open issues

- Embeds `![[Subject:Note]]`, MCP tools, Lab, Literature and Study stay per workspace. Manual
  checks remain: native pickers, Recycle Bin contents, OS notification display.
- Inbox is recognised by name and kind; the workspace DTO has no flag for it.

## Next after review: Phase 7 (Tauri mobile shell, touch layout, workspace rescans)
