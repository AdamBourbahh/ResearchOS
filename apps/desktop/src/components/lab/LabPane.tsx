import { useEffect, useState } from "react";
import type { ExperimentRun } from "../../bindings/ExperimentRun";
import type { Hypothesis } from "../../bindings/Hypothesis";
import type { RunDiff } from "../../bindings/RunDiff";
import type { RunPage } from "../../bindings/RunPage";
import type { BandMode } from "../../bindings/BandMode";
import {
  hypothesesList,
  hypothesisCreate,
  labDiff,
  labExportTable,
  labRun,
  labRuns,
} from "../../ipc/lab";
import { toIpcError } from "../../ipc/core";
import { subscribeApp } from "../../lib/bus";
import { usePanes } from "../../stores/panes";
import { useAgentContext } from "../../stores/agentContext";
import { LabChart } from "./LabChart";
import { HypothesisView } from "./HypothesisView";

const button =
  "rounded border border-line-strong px-2 py-1 text-xs text-dim hover:bg-hover disabled:opacity-40";
const input =
  "rounded border border-line-strong bg-bg px-2 py-1 text-xs text-fg";
function useRevision() {
  const [rev, bump] = useState(0);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const off = subscribeApp((e) => {
      if (e.type === "entity" || e.type === "index") {
        clearTimeout(timer);
        timer = setTimeout(() => bump((n) => n + 1), 100);
      }
    });
    return () => {
      off();
      clearTimeout(timer);
    };
  }, []);
  return rev;
}
export default function LabPane({
  tab,
  selected,
}: {
  tab: "runs" | "hypotheses";
  selected: string | null;
}) {
  return (
    <div className="flex h-full min-h-0 flex-col">
      <nav
        className="flex shrink-0 gap-1 border-b border-line px-3 py-2"
        aria-label="Lab views"
      >
        {(["runs", "hypotheses"] as const).map((t) => (
          <button
            type="button"
            key={t}
            aria-current={tab === t ? "page" : undefined}
            className={`${button} ${tab === t ? "bg-accent-dim text-fg" : ""}`}
            onClick={() => usePanes.getState().showLab(t)}
          >
            {t === "runs" ? "Experiment ledger" : "Hypothesis registry"}
          </button>
        ))}
      </nav>
      {tab === "runs" ? (
        <Runs key="runs" selected={selected} />
      ) : (
        <Hypotheses key="hypotheses" selected={selected} />
      )}
    </div>
  );
}
function Runs({ selected }: { selected: string | null }) {
  const rev = useRevision();
  const [text, setText] = useState(""),
    [query, setQuery] = useState(""),
    [offset, setOffset] = useState(0),
    [page, setPage] = useState<RunPage>({ runs: [], total: 0 });
  const [chosen, setChosen] = useState<ExperimentRun[]>([]),
    [metric, setMetric] = useState("loss"),
    [x, setX] = useState("step"),
    [smooth, setSmooth] = useState(0),
    [band, setBand] = useState<BandMode>("none");
  const [diff, setDiff] = useState<RunDiff | null>(null),
    [latex, setLatex] = useState<string | null>(null),
    [error, setError] = useState<string | null>(null),
    [busy, setBusy] = useState(true);
  useEffect(() => {
    const t = setTimeout(() => {
      setQuery(text);
      setOffset(0);
    }, 150);
    return () => clearTimeout(t);
  }, [text]);
  useEffect(() => {
    let alive = true;
    setBusy(true);
    void labRuns({ text: query, hypothesis: null, offset, limit: 50 })
      .then(
        (p) => {
          if (alive) {
            setPage(p);
            setError(null);
          }
        },
        (e) => {
          if (alive) setError(toIpcError(e).message);
        },
      )
      .finally(() => {
        if (alive) setBusy(false);
      });
    return () => {
      alive = false;
    };
  }, [query, offset, rev]);
  useEffect(() => {
    let alive = true;
    if (selected)
      void labRun(selected).then(
        (r) => {
          if (alive) setChosen([r]);
        },
        (e) => {
          if (alive) setError(toIpcError(e).message);
        },
      );
    return () => {
      alive = false;
    };
  }, [selected]);
  // Refresh selections even when their rows are on another page; deleted runs disappear.
  useEffect(() => {
    let alive = true;
    const ids = chosen.map((r) => r.id);
    if (ids.length)
      void Promise.all(ids.map((id) => labRun(id).catch(() => null))).then(
        (rs) => {
          if (alive)
            setChosen(rs.filter((r): r is ExperimentRun => r !== null));
        },
      );
    return () => {
      alive = false;
    };
  }, [rev]);
  useEffect(() => {
    let alive = true;
    setDiff(null);
    if (chosen.length === 2)
      void labDiff(chosen[0]!.id, chosen[1]!.id).then(
        (d) => {
          if (alive) setDiff(d);
        },
        (e) => {
          if (alive) setError(toIpcError(e).message);
        },
      );
    return () => {
      alive = false;
    };
  }, [chosen]);
  const metrics = (chosen[0]?.metrics ?? [])
    .filter((m) =>
      chosen.every((r) => r.metrics.some((n) => n.name === m.name)),
    )
    .map((m) => m.name);
  const activeMetric = metrics.includes(metric)
    ? metric
    : (metrics.find((m) => m !== "step" && m !== "time") ??
      metrics[0] ??
      "loss");
  // `step` is implicit (row index) in Rust; other x columns must exist in every run.
  const xColumns = Array.from(new Set(["step", ...metrics]));
  const activeX = xColumns.includes(x) ? x : "step";
  const toggle = (r: ExperimentRun) => {
    setLatex(null);
    setChosen((rs) =>
      rs.some((n) => n.id === r.id)
        ? rs.filter((n) => n.id !== r.id)
        : rs.length < 8
          ? [...rs, r]
          : rs,
    );
  };
  const exportTable = async () => {
    try {
      setLatex(
        await labExportTable(
          chosen.map((r) => r.id),
          [activeMetric],
        ),
      );
    } catch (e) {
      setError(toIpcError(e).message);
    }
  };
  return (
    <div className="min-h-0 flex-1 overflow-auto">
      <div className="flex flex-wrap items-center gap-2 border-b border-line px-3 py-2">
        <input
          aria-label="Search runs"
          placeholder="Search experiments"
          className={input}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
        <span className="font-mono text-2xs tabular-nums text-faint">
          {page.total} runs · {chosen.length}/8 selected
        </span>
        <button
          type="button"
          className={`${button} ml-auto`}
          disabled={!chosen.length}
          onClick={() => setChosen([])}
        >
          Clear selection
        </button>
      </div>
      {error && (
        <p role="alert" className="px-3 py-2 text-xs text-err">
          {error}
        </p>
      )}
      <div className="max-h-[240px] overflow-auto border-b border-line">
        <table className="w-full text-left text-xs">
          <thead className="sticky top-0 bg-raised text-faint">
            <tr>
              <th className="w-8" />
              <th className="py-1">Run</th>
              <th>Status</th>
              <th>Hypothesis</th>
              <th className="text-right">Metrics</th>
              <th className="w-8 pr-3" />
            </tr>
          </thead>
          <tbody>
            {page.runs.map((r) => (
              <tr
                key={r.id}
                className={`border-t border-line ${chosen.some((s) => s.id === r.id) ? "bg-accent-dim" : "hover:bg-hover"}`}
              >
                <td className="px-3 py-1">
                  <input
                    type="checkbox"
                    aria-label={`Select ${r.name}`}
                    checked={chosen.some((s) => s.id === r.id)}
                    disabled={
                      chosen.length >= 8 && !chosen.some((s) => s.id === r.id)
                    }
                    onChange={() => toggle(r)}
                  />
                </td>
                <td>
                  <button
                    type="button"
                    className="max-w-[30ch] truncate text-fg"
                    title={r.sourcePath}
                    onClick={() => setChosen([r])}
                  >
                    {r.name}
                  </button>
                  <div className="font-mono text-2xs text-faint">{r.id}</div>
                </td>
                <td className={r.status === "failed" ? "text-err" : "text-dim"}>
                  {r.status}
                </td>
                <td>
                  <button
                    type="button"
                    className="font-mono text-warn"
                    onClick={() =>
                      r.hypothesis &&
                      usePanes.getState().showLab("hypotheses", r.hypothesis)
                    }
                  >
                    {r.hypothesis ?? "—"}
                  </button>
                </td>
                <td className="text-right font-mono tabular-nums text-dim">
                  {r.metrics.length}
                </td>
                <td className="pr-3 text-right">
                  <button
                    type="button"
                    aria-label={`Pin ${r.name} to agent context`}
                    title="Pin to agent context"
                    className="rounded border border-line-strong px-1.5 text-2xs text-dim hover:bg-hover"
                    onClick={() => useAgentContext.getState().pin({ target: { type: "run", id: r.id }, label: r.name, estTokens: 0 })}
                  >
                    Pin
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {page.runs.length === 0 && (
          <p className="p-3 text-sm text-faint">
            {busy
              ? "Loading experiments…"
              : query
                ? "No runs match this search."
                : "Add CSV, JSONL, or Parquet logs under experiments/. They appear here automatically."}
          </p>
        )}
      </div>
      <div className="flex items-center gap-2 px-3 py-1 text-2xs text-faint">
        <button
          type="button"
          className={button}
          disabled={offset === 0}
          onClick={() => setOffset((n) => Math.max(0, n - 50))}
        >
          Previous runs
        </button>
        <span>
          {page.total ? offset + 1 : 0}–{Math.min(offset + 50, page.total)} /{" "}
          {page.total}
        </span>
        <button
          type="button"
          className={button}
          disabled={offset + 50 >= page.total}
          onClick={() => setOffset((n) => n + 50)}
        >
          Next runs
        </button>
      </div>
      {chosen.length > 0 ? (
        <>
          <div className="flex flex-wrap items-center gap-3 border-y border-line px-3 py-2 text-xs text-dim">
            <label>
              Metric{" "}
              <select
                aria-label="Metric"
                className={input}
                value={activeMetric}
                onChange={(e) => setMetric(e.target.value)}
              >
                {metrics.map((m) => (
                  <option key={m}>{m}</option>
                ))}
              </select>
            </label>
            <label>
              X{" "}
              <select
                aria-label="X axis"
                className={input}
                value={activeX}
                onChange={(e) => setX(e.target.value)}
              >
                {xColumns.map((m) => (
                  <option key={m}>{m}</option>
                ))}
              </select>
            </label>
            <label className="flex items-center gap-1">
              EMA{" "}
              <input
                aria-label="EMA smoothing"
                type="range"
                min="0"
                max="0.95"
                step="0.05"
                value={smooth}
                onChange={(e) => setSmooth(Number(e.target.value))}
              />
              <span className="w-7 font-mono tabular-nums">
                {smooth.toFixed(2)}
              </span>
            </label>
            <label>
              Band{" "}
              <select
                aria-label="Confidence band"
                className={input}
                disabled={chosen.length < 2}
                value={chosen.length < 2 ? "none" : band}
                onChange={(e) => setBand(e.target.value as BandMode)}
              >
                <option value="none">Individual runs</option>
                <option value="std">Mean ± std</option>
                <option value="minmax">Min / max</option>
              </select>
            </label>
            <button
              type="button"
              className={`${button} ml-auto`}
              onClick={() => void exportTable()}
            >
              Export LaTeX
            </button>
          </div>
          {metrics.length > 0 ? (
            <LabChart
              request={{
                runIds: chosen.map((r) => r.id),
                metric: activeMetric,
                x: activeX,
                maxPoints: 4096,
                smooth,
                band: chosen.length < 2 ? "none" : band,
                range: null,
              }}
            />
          ) : (
            <p className="p-3 text-xs text-warn">
              These runs have no common numeric metric.
            </p>
          )}
          {chosen.length === 1 && <RunDetails run={chosen[0]!} />}
          {diff && (
            <div className="border-t border-line p-3">
              <p className="mb-2 text-xs text-dim">
                Run diff: {diff.left} → {diff.right}
              </p>
              <div className="max-h-56 overflow-auto">
                <table className="w-full text-left font-mono text-2xs tabular-nums">
                  <thead className="text-faint">
                    <tr>
                      <th>Field</th>
                      <th>Left</th>
                      <th>Right</th>
                    </tr>
                  </thead>
                  <tbody>
                    {diff.changes.slice(0, 100).map((c) => (
                      <tr key={c.field} className="border-t border-line">
                        <td className="py-1 text-dim">{c.field}</td>
                        <td className="text-warn">{c.left ?? "—"}</td>
                        <td className="text-ok">{c.right ?? "—"}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                {diff.changes.length === 0 && (
                  <p className="text-xs text-faint">No differences.</p>
                )}
                {diff.changes.length > 100 && (
                  <p className="text-xs text-faint">
                    Showing first 100 of {diff.changes.length} differences.
                  </p>
                )}
              </div>
            </div>
          )}
          {latex !== null && (
            <div className="border-t border-line p-3">
              <div className="mb-2 flex gap-2">
                <span className="text-xs text-dim">LaTeX table</span>
                <button
                  type="button"
                  className={button}
                  onClick={() => setLatex(null)}
                >
                  Close export
                </button>
              </div>
              <textarea
                aria-label="LaTeX table"
                readOnly
                value={latex}
                rows={8}
                className="w-full resize-y rounded border border-line-strong bg-bg p-2 font-mono text-xs text-fg"
                onFocus={(e) => e.currentTarget.select()}
              />
            </div>
          )}
        </>
      ) : (
        <p className="px-3 py-6 text-sm text-faint">
          Select up to eight runs to plot metrics. Select two to compare
          parameters and results.
        </p>
      )}
    </div>
  );
}
function RunDetails({ run: r }: { run: ExperimentRun }) {
  return (
    <div className="selectable border-t border-line p-3 font-mono text-2xs tabular-nums">
      <dl className="grid grid-cols-[90px_1fr] gap-x-3 gap-y-1">
        <dt className="text-faint">Source</dt>
        <dd>{r.sourcePath}</dd>
        <dt className="text-faint">Git SHA</dt>
        <dd>{r.gitSha ?? "—"}</dd>
        <dt className="text-faint">Duration</dt>
        <dd>
          {r.endedAt === null ? "Running" : `${r.endedAt - r.startedAt} ms`}
        </dd>
        <dt className="text-faint">Hardware</dt>
        <dd>
          {r.hardware
            ? [r.hardware.host, r.hardware.cpu, ...r.hardware.gpus]
                .filter(Boolean)
                .join(", ")
            : "—"}
        </dd>
        {Object.entries(r.hyperparams).map(([k, v]) => (
          <div key={k} className="contents">
            <dt className="text-faint">{k}</dt>
            <dd>{String(v)}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}
function Hypotheses({ selected }: { selected: string | null }) {
  const rev = useRevision();
  const [items, setItems] = useState<Hypothesis[]>([]),
    [offset, setOffset] = useState(0),
    [id, setId] = useState<string | null>(selected),
    [statement, setStatement] = useState(""),
    [error, setError] = useState<string | null>(null),
    [creating, setCreating] = useState(false);
  useEffect(() => setId(selected), [selected]);
  useEffect(() => {
    let alive = true;
    void hypothesesList(offset).then(
      (h) => {
        if (alive) {
          setItems(h);
          setError(null);
        }
      },
      (e) => {
        if (alive) setError(toIpcError(e).message);
      },
    );
    return () => {
      alive = false;
    };
  }, [rev, offset]);
  const create = async () => {
    setCreating(true);
    try {
      const h = await hypothesisCreate(statement);
      setStatement("");
      setItems((prev) => [h, ...prev].slice(0, 50));
      setId(h.id);
    } catch (e) {
      setError(toIpcError(e).message);
    } finally {
      setCreating(false);
    }
  };
  return (
    <div className="min-h-0 flex-1 overflow-auto">
      <form
        className="flex gap-2 border-b border-line p-3"
        onSubmit={(e) => {
          e.preventDefault();
          void create();
        }}
      >
        <input
          aria-label="Hypothesis statement"
          placeholder="State a testable hypothesis"
          className={`${input} min-w-0 flex-1`}
          value={statement}
          onChange={(e) => setStatement(e.target.value)}
          maxLength={4096}
        />
        <button className={button} disabled={!statement.trim() || creating}>
          New hypothesis
        </button>
      </form>
      {error && (
        <p role="alert" className="p-3 text-xs text-err">
          {error}
        </p>
      )}
      <div className="max-h-64 overflow-auto border-b border-line">
        {items.map((h) => (
          <button
            type="button"
            key={h.id}
            onClick={() => setId(h.id)}
            className={`flex w-full items-baseline gap-3 border-b border-line px-3 py-2 text-left text-sm ${id === h.id ? "bg-accent-dim" : "hover:bg-hover"}`}
          >
            <span className="font-mono text-xs text-warn">{h.id}</span>
            <span className="min-w-0 flex-1 truncate">{h.statement}</span>
            <span className="text-2xs text-faint">{h.status}</span>
            <span className="font-mono text-2xs text-dim">
              {h.runs.length} runs
            </span>
          </button>
        ))}
        {!items.length && (
          <p className="p-3 text-sm text-faint">
            Create a hypothesis here, or add Markdown files with YAML
            frontmatter under hypotheses/.
          </p>
        )}
      </div>
      <div className="flex gap-2 px-3 py-2">
        <button
          type="button"
          className={button}
          disabled={!offset}
          onClick={() => setOffset((n) => Math.max(0, n - 50))}
        >
          Previous hypotheses
        </button>
        <button
          type="button"
          className={button}
          disabled={items.length < 50}
          onClick={() => setOffset((n) => n + 50)}
        >
          Next hypotheses
        </button>
      </div>
      {id && <HypothesisView id={id} />}
    </div>
  );
}
