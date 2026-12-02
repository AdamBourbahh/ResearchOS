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
- Today aggregates every workspace. Reminders run on one Rust thread with desktop notifications.
- Files manage any file type with tags, duplicates, the Recycle Bin, and office text in search.
- The global Inbox captures dropped files, links and text, and files them to a workspace.
- MCP gains `list_tasks` and `add_task`, which needs write approval. File text hits now honour `denyPaths`.
- The UI adds a navigation rail, Settings with a test notification, and first-run onboarding.
- Linux packages (deb/rpm/AppImage) and a tag-triggered GitHub release workflow.
- Files open in an in-app viewer: any PDF, images, rendered Markdown and LaTeX, archives, hex.
- Library folder `~/ALL-IN-ONE` holds every workspace and the Inbox for external sync;
  caches are per device; renamed to ALL-IN-ONE with automatic migration of app data.

## Verification

- Formatting, Clippy, 694 Rust tests, 413 UI tests, TypeScript, release build and bindings passed.
- 184 native E2E checks passed: Planner (75), Agent/MCP (32), Literature (29), Study (21),
  Lab (16), and the editor and knowledge graph (11).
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
Start Phase 7 with the Tauri mobile shell, touch layout, workspace rescans, and file sync.
