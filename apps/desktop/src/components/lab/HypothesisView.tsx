import { useEffect, useState } from "react";
import type { Hypothesis } from "../../bindings/Hypothesis";
import { hypothesisRead } from "../../ipc/lab";
import { toIpcError } from "../../ipc/core";
import { subscribeApp } from "../../lib/bus";
import { usePanes } from "../../stores/panes";

export function HypothesisView({
  id,
  compact = false,
}: {
  id: string;
  compact?: boolean;
}) {
  const [h, setH] = useState<Hypothesis | null>(null),
    [error, setError] = useState<string | null>(null),
    [rev, bump] = useState(0);
  useEffect(
    () =>
      subscribeApp((e) => {
        if (
          e.type === "index" ||
          (e.type === "entity" &&
            (e.entity.type === "run" ||
              (e.entity.type === "hypothesis" && e.entity.id === id)))
        )
          bump((n) => n + 1);
      }),
    [id],
  );
  useEffect(() => {
    let alive = true;
    setError(null);
    void hypothesisRead(id).then(
      (h) => {
        if (alive) setH(h);
      },
      (e) => {
        if (alive) {
          setH(null);
          setError(toIpcError(e).message);
        }
      },
    );
    return () => {
      alive = false;
    };
  }, [id, rev]);
  if (error)
    return (
      <p role="alert" className="p-3 text-xs text-err">
        {error}
      </p>
    );
  if (!h) return <p className="p-3 text-xs text-faint">Loading hypothesis…</p>;
  return (
    <article className="selectable space-y-3 p-3 text-sm">
      <div className="flex items-center gap-2">
        <span className="font-mono text-warn">{h.id}</span>
        <span className="rounded border border-line-strong px-1.5 text-xs text-dim">
          {h.status}
        </span>
        {compact && (
          <button
            type="button"
            className="ml-auto text-accent"
            onClick={() => usePanes.getState().showLab("hypotheses", h.id)}
          >
            Open registry
          </button>
        )}
      </div>
      <p className="text-lg text-fg">{h.statement}</p>
      {h.theoreticalBasis && (
        <p className="max-w-[80ch] whitespace-pre-wrap text-dim">
          {h.theoreticalBasis}
        </p>
      )}
      {h.successCriteria.length > 0 && (
        <div>
          <p className="text-xs text-faint">Success criteria</p>
          <ul className="list-inside list-disc text-dim">
            {h.successCriteria.map((s, i) => (
              <li key={i}>{s}</li>
            ))}
          </ul>
        </div>
      )}
      {!compact && h.variables.length > 0 && (
        <table className="w-full text-left text-xs">
          <thead>
            <tr className="text-faint">
              <th>Variable</th>
              <th>Role</th>
              <th>Description</th>
            </tr>
          </thead>
          <tbody>
            {h.variables.map((v, i) => (
              <tr key={i} className="border-t border-line">
                <td className="py-1 font-mono">{v.name}</td>
                <td>{v.role}</td>
                <td>{v.description}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <div className="flex flex-wrap gap-2 text-xs">
        <span className="text-faint">Evidence runs</span>
        {h.runs.length === 0 ? (
          <span className="text-dim">No runs linked yet</span>
        ) : (
          h.runs.map((id) => (
            <button
              key={id}
              type="button"
              className="font-mono text-accent"
              onClick={() => usePanes.getState().showLab("runs", id)}
            >
              {id}
            </button>
          ))
        )}
      </div>
      {!compact && (
        <>
          <p className="text-xs text-dim">
            {h.papers.map((p) => `@${p}`).join(", ")}
          </p>
          <p className="font-mono text-2xs text-faint">
            Edit hypotheses/{h.id}.md to update the statement, status,
            variables, and success criteria.
          </p>
        </>
      )}
    </article>
  );
}
