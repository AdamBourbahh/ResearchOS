# STATE - ALL-IN-ONE (codename ResearchOS)

Phase **8 implemented and verified, awaiting review** (2026-12-01)
SQLite schema v9 | binary IPC v1

## Done

- P0–P6 cover the workspace, search, editor, graph, Lab, Literature, Agents and MCP, and
  Study (FSRS) with capsule exports. CSV sheets and note views are in Data.
- P8 merges Locked-In into the workspace. Tasks are notes under `planner/tasks/`, while
  subjects, schedule and grades live in `planner/*.yaml` and focus in `.researchos/focus.jsonl`.
- P8 adds quick add in English and Spanish, urgency groups, the weekly schedule with drag,
  grades with the needed grade, Pomodoro stats, .ics export and an idempotent Locked-In import.
- Today aggregates every workspace; reminders run on one Rust thread. Files manage any file
  type (tags, duplicates, Recycle Bin); the global Inbox files captures into workspaces.
- MCP `list_tasks`/`add_task`; navigation rail, Settings and first-run onboarding.
- Post-P8: Linux deb/rpm/AppImage + tag-triggered release; in-app viewer (any PDF, images,
  rendered Markdown/LaTeX, archives, hex); library `~/ALL-IN-ONE` for external sync with
  per-device caches; renamed ALL-IN-ONE (app data migrated). Rust 714, UI 429 tests green.

## Verification

- P8 gate: fmt, Clippy, Rust/UI tests, TypeScript, release build, bindings; 184 native E2E
  checks (Planner 75, Agent/MCP 32, Literature 29, Study 21, Lab 16, editor/graph 11).
- All 13 P8 acceptance criteria are covered by E2E or Rust tests.

## Measured on this PC

- First paint 329.8 ms median and 351.8 ms max (<400 ms).
- Search 50,000 notes p95 5.26 ms (<15 ms). Today over 5 x 500 tasks p50 7.5 ms (<50 ms).
- Idle RAM 188.6 MB private total, above the owner-deferred 120 MB budget.

## Open issues

- Manual checks remain: the native pickers, Windows Recycle Bin contents, and OS notification display.
- Inbox is recognised in the UI by its name and kind; the workspace DTO has no flag for it.
- Locked-In live data still needs export (Settings > Backup) and import by the owner.

## Next after review
Phase 7: Tauri mobile shell, touch layout and workspace rescans (sync is the library folder).
