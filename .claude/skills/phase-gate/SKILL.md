---
name: phase-gate
description: End-of-phase verification checklist for ResearchOS - clippy -D warnings, cargo test, tsc, vite build, acceptance criteria, STATE.md update, then STOP for user approval. Use at the end of every roadmap phase (the verifier subagent runs it).
---

# Phase gate

Run from the repo root. Rust on this PC: `$env:Path = "$HOME\.cargo\bin;" + $env:Path` if
`cargo` is not found.

## 1. Rust
```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 2. Bindings drift
```powershell
cargo test -p core-domain
git status --porcelain apps/desktop/src/bindings
```
Must print nothing new after the run (bindings committed and current).

## 3. Frontend (from Phase 1 on - skip while `apps/desktop/package.json` does not exist)
```powershell
pnpm -C apps/desktop install --frozen-lockfile
pnpm -C apps/desktop tsc
pnpm -C apps/desktop test --run
pnpm -C apps/desktop build
```
Phase 0 only (no package yet): type-check the generated bindings directly:
```powershell
npx -y -p typescript tsc --noEmit --strict --skipLibCheck (Get-ChildItem apps/desktop/src/bindings/*.ts).FullName
```

## 4. App (from Phase 1 on)
```powershell
pnpm install; pnpm tauri build --no-bundle          # repo root; never plain cargo build
cargo run --release -p core-storage --example search_bench
pwsh scripts/perf-probe.ps1 -Workspace <folder with notes> -Runs 7
```
Kill leftover `all-in-one` processes first (a running exe blocks the rebuild).
Report measured numbers against `docs/ARCHITECTURE.md` budgets, never estimates.

## 5. Acceptance criteria
Check each criterion for the phase in `docs/ARCHITECTURE.md` section "Roadmap" one by one;
mark pass/fail with the evidence (test name, command, measured number).

## 6. Report format (verifier -> root, max ~20 lines)
```
PHASE <n> GATE: PASS|FAIL
fmt: ok | clippy: ok | test: 42 passed | tsc: ok | build: ok
criteria: 5/5  (fail: <criterion> - <one-line reason>)
errors (first 5 lines only, file:line + message)
```
Never paste full compiler or test logs.

## 7. Close the phase
- Update `STATE.md` (hard limit 40 lines): done modules, schema version, open issues,
  exact next phase entry point.
- Commit: `Phase <n>: <summary>`.
- STOP and wait for user approval. Do not start the next phase.
