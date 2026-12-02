# STATE - ALL-IN-ONE (codename ResearchOS)

Phases **9-10** done (Gemini Notebook bridge, Workspace Assistant); 11-12 in progress (see HANDOFF.md)
SQLite schema v9 (unchanged) | binary IPC v1

## Done

- P0–P6: workspace, search, editor, graph, Lab, Literature, MCP, Study (FSRS), Data views.
- P8 merges Locked-In: tasks under `planner/tasks/`, shared subjects, schedule and grades in
  `<library>/.shared/planner/`, focus in `.researchos/focus.jsonl`; Today aggregates all.
- Post-P8: Linux packages + tag release; in-app viewer; library `~/ALL-IN-ONE`; renamed app.
- Subject workspaces: each catalog subject gets a library workspace (`subject` in
  `workspace.toml`; created at startup and on catalog save, renames follow, removals unlink).
  Switcher groups by subject; "Open" in Subjects; `Open subject: X` in Ctrl+K.
- Library knowledge (`core_storage::library_index`): other workspaces' indexes open on demand,
  rescan in the background after 30 s. Ctrl+K searches every workspace; `[[Subject:Note]]` and
  unique plain links cross workspaces (`note_locate`), backlinks and `[[` completion too.
  Graph pane: "This workspace" (default) or "Whole library", coloured by subject.
- P9: `core-notebooklm` wraps `nlm` (login health, link/create notebook in
  `.researchos/notebooklm.json`, SHA-256 source sync, grounded query, Studio artifacts) and
  keeps `.researchos/agent_context/` extracts; Files sync badges; renew-login banner.
- P10: API-key chat removed; Workspace Assistant panel (NotebookLM grounded / Verifier /
  Editor via Claude Code templates, agy in the PTY), agent-edit diff/undo and merge.

## Verification

- Latest gate (P10): fmt, Clippy -D warnings, Rust 715 + UI 438 tests, tsc, Vite build, rg scan.
- Linux run: Rust 1.100, GTK/WebKit `-dev` in `~/.local/tauri-sysroot` (`PKG_CONFIG_PATH`,
  `LIBRARY_PATH`); `tauri build`, perf-probe and CDP E2E not run (Windows/WebView2 only).

## Measured

- First paint 329.8 ms median (P8, Windows). Search 50,000 notes p95 8.01 ms; same notes
  in 5 workspaces searched together p95 7.15 ms (<15 ms). Idle RAM 188.6 MB (> 120 MB, deferred).

## Open issues

- Embeds `![[Subject:Note]]`, MCP tools, Lab, Literature, Study stay per workspace; `agy`
  untested here (not installed). Manual checks: native pickers, Recycle Bin, notifications.

## Next after review: Phase 7 (Tauri mobile shell, touch layout, workspace rescans)
