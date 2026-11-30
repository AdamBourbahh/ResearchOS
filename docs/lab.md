# Lab (Phase 3)

Open **Experiment ledger** or **Hypothesis registry** from Ctrl/Cmd+K. Plain files
remain the source of truth; schema v3 only caches summaries, metrics and search text.

## Experiment logs

Put numeric CSV/TSV, JSONL/NDJSON or Parquet files anywhere under `experiments/`.
Each file is one run. Its stable id is its path relative to `experiments/`, **including
the extension** (for example `baseline/train.csv`). This avoids collisions between
different formats or logs in the same folder. Renaming a file changes its run id.
Hidden directories and symlinks are not followed.

CSV headers are required and must be unique. Quoted commas, quoted newlines, CRLF,
and a UTF-8 BOM are supported. JSONL rows must be objects; later/sparse numeric
columns are discovered. Missing/non-finite numeric cells are gaps. Non-numeric
columns are excluded from metric summaries. Malformed files report an indexing
error and retain their last valid summary until corrected or deleted.

The default x axis is `step`; absent step columns use the zero-based row number.
Choose any numeric column as x. X must be finite and strictly increasing. `time`
is seconds: values >= 100,000,000 are treated as Unix epoch seconds and normalized
in f64 before storing f32. Smaller values are elapsed seconds. Absolute time charts
are relative to metadata `startedAt`, or the first timestamp when it is absent.
Epoch milliseconds must be converted to seconds by the log producer.

An optional sibling `train.meta.json` takes precedence over the folder's `meta.json`:

```json
{
  "name": "Warmup 500",
  "status": "completed",
  "hyperparams": { "lr": 0.0003, "warmup": 500, "amp": true },
  "gitSha": "a1b2c3d",
  "hypothesis": "H-01",
  "startedAt": 1800000000000,
  "endedAt": 1800000060000,
  "hardware": { "host": "lab-01", "cpu": "Ryzen", "gpus": ["RTX 4090"], "ramMb": 32768 }
}
```

Metadata timestamps are Unix milliseconds. Without metadata, status is `running`,
name is the run id, and start time is the first absolute timestamp or file mtime.
Metadata changes, appends, renames and deletions refresh the ledger automatically.

## Charts and comparisons

Select up to eight runs in the ledger. Metric choices are their common numeric
columns. EMA's smoothing weight is 0 (raw) to <1; a gap resets the EMA. Smoothing
precedes range selection, preserving continuity while zooming. LTTB preserves
endpoints and prominent changes, with a hard cap of 8192 points per series.

Drag to zoom, Shift-drag to pan, scroll to zoom, or use Reset view. A changed x
window requests fresh Rust sampling. Only the sampled binary payload crosses IPC;
the decoder creates views into the response buffer. The small renderer adapter
converts NaN gaps to uPlot's null representation when required.

Bands are computed from full smoothed curves, before LTTB, on the first selected
run's x grid within the common interval. Other runs are linearly interpolated;
missing samples yield gaps. `std` means population standard deviation around the
mean, and `minmax` means the cross-run envelope. It is not a statistical confidence
interval. Select two runs for a metadata/parameter/metric diff. Export LaTeX creates
a selectable table of the selected metric's last finite value, with escaped labels.

## Hypotheses and live embeds

Create a hypothesis from the registry, or add `hypotheses/H-01.md`:

```yaml
---
id: H-01
statement: Warmup reduces early loss spikes
status: testing
theoreticalBasis: Smaller early updates stabilize optimization.
successCriteria: ["Peak loss below 4 in the first 500 steps"]
variables:
  - { name: warmup, role: independent }
  - { name: loss, role: dependent }
  - { name: seed, role: control }
papers: []
runs: []
---
Evidence and observations go here.
```

The id must match the filename. Missing `created`/`updated` use file mtime; valid
statuses are proposed, testing, supported, refuted and inconclusive. The registry
merges explicit `runs` with runs whose metadata references the hypothesis. Edit the
file to update its contents; live views refresh after the watcher indexes it.

Markdown transclusions support:

```text
![[hypothesis:H-01]]
![[chart:baseline/train.csv|metric=loss]]
![[chart:baseline/train.csv,warmup/train.csv|metric=val_loss|x=step|smooth=0.8|band=std]]
```

Chart options are `metric` (default `loss`), `x` (default `step`), `smooth` (default
0) and `band` (`none`, `std`, `minmax`). Every open chart/hypothesis embed subscribes
to workspace entity changes and releases its plot/listeners when removed.

## Verification

`cargo test --workspace` includes parser, numeric, cache-rebuild and real watcher
tests; Parquet tests run with the desktop's enabled feature. Run
`cargo run --release -p core-lab --example ingest_bench` for the 1M-row CSV budget.
`pwsh scripts/e2e/run-lab.ps1` exercises the release app with eight million-row logs.
