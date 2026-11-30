import { useEffect, useRef, useState } from "react";
import type { SeriesRequest } from "../../bindings/SeriesRequest";
import type { Series } from "../../ipc/binary";
import { labSeries } from "../../ipc/lab";
import { toIpcError } from "../../ipc/core";
import { subscribeApp } from "../../lib/bus";
import { useTheme } from "../../stores/theme";
import { mountPlot, PLOT_COLORS } from "./plot";

export function LabChart({
  request,
  compact = false,
}: {
  request: SeriesRequest;
  compact?: boolean;
}) {
  const host = useRef<HTMLDivElement>(null);
  const theme = useTheme((s) => s.theme);
  const [width, setWidth] = useState(600),
    [range, setRange] = useState<[number, number] | null>(null);
  const [revision, refresh] = useState(0),
    [series, setSeries] = useState<Series[]>([]),
    [error, setError] = useState<string | null>(null),
    [busy, setBusy] = useState(false);
  const signature = JSON.stringify(request);
  useEffect(() => setRange(null), [signature]);
  useEffect(() => {
    const el = host.current;
    if (!el) return;
    const observer = new ResizeObserver(() =>
      setWidth(Math.max(160, el.clientWidth)),
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const off = subscribeApp((e) => {
      if (
        e.type === "index" ||
        (e.type === "entity" &&
          e.entity.type === "run" &&
          request.runIds.includes(e.entity.id))
      ) {
        clearTimeout(timer);
        timer = setTimeout(() => refresh((n) => n + 1), 100);
      }
    });
    return () => {
      off();
      clearTimeout(timer);
    };
  }, [signature]); // request is a small DTO, not numeric data.
  useEffect(() => {
    let alive = true;
    setBusy(true);
    setError(null);
    const r: SeriesRequest = {
      ...(JSON.parse(signature) as SeriesRequest),
      maxPoints: Math.min(8192, Math.max(3, Math.round(2 * width))),
      range,
    };
    void labSeries(r)
      .then(
        (s) => {
          if (alive) setSeries(s);
        },
        (e) => {
          if (alive) {
            setSeries([]);
            setError(toIpcError(e).message);
          }
        },
      )
      .finally(() => {
        if (alive) setBusy(false);
      });
    return () => {
      alive = false;
    };
  }, [signature, width, range, revision]);
  useEffect(() => {
    if (host.current && series.some((s) => s.x.length))
      return mountPlot(host.current, series, setRange);
  }, [series, theme]);
  return (
    <div
      className="flex min-h-0 flex-col"
      aria-label={`Chart: ${request.metric}`}
    >
      <div className="flex items-center gap-3 px-3 py-1 text-2xs text-faint">
        <span className="font-mono text-dim">{request.metric}</span>
        {!compact && (
          <span>Drag to zoom · Shift-drag to pan · Scroll to zoom</span>
        )}
        <button
          type="button"
          className="ml-auto text-accent"
          onClick={() => {
            setRange(null);
            refresh((n) => n + 1);
          }}
        >
          Reset view
        </button>
        {busy && <span role="status">Loading…</span>}
      </div>
      {error && (
        <p role="alert" className="px-3 py-1 text-xs text-err">
          {error}
        </p>
      )}
      <div
        ref={host}
        className="lab-plot min-w-0"
        style={{ height: compact ? 220 : 300 }}
      />
      {!busy && !error && series.every((s) => s.x.length === 0) && (
        <p className="px-3 text-xs text-faint">
          No samples in this range. Reset the view to show the full run.
        </p>
      )}
      <div className="flex flex-wrap gap-x-4 px-3 py-1 font-mono text-2xs tabular-nums text-dim">
        {series.map((s, i) => (
          <span key={s.id} className="inline-flex items-center gap-1.5">
            <span
              aria-hidden="true"
              className="h-0.5 w-3 shrink-0"
              style={{
                backgroundColor: `var(--color-${PLOT_COLORS[i % PLOT_COLORS.length]})`,
              }}
            />
            {s.id}: {s.x.length.toLocaleString()} / {s.nSource.toLocaleString()}{" "}
            points
          </span>
        ))}
      </div>
    </div>
  );
}
