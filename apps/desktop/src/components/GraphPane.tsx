import { useCallback, useEffect, useRef, useState } from "react";
import type { GraphData } from "../bindings/GraphData";
import type { GraphScope } from "../bindings/GraphScope";
import type { CitationGraph } from "../bindings/CitationGraph";
import type { CitationKind } from "../bindings/CitationKind";
import { graphQuery } from "../ipc/graph";
import { subscribeApp } from "../lib/bus";
import { boundsOfXY, fitBounds, panBy, zoomAround, type Camera } from "../lib/graphCamera";
import { buildGraphModel, hitNode, type GraphModel } from "../lib/graphModel";
import { splitTarget } from "../lib/links";
import { offerCreate, openNoteIn } from "../lib/noteActions";
import { subjectColor } from "../lib/planner/subjects";
import { subjectOf, workspaceTag } from "../lib/workspace/subjects";
import { usePanes } from "../stores/panes";
import { useSubjects } from "../stores/subjects";
import { useTheme } from "../stores/theme";
import { reportError } from "../stores/toast";
import { useWorkspace } from "../stores/workspace";

const REQUERY_DEBOUNCE_MS = 400;
const CLICK_SLOP_PX = 4;
const LABEL_CAP = 250;
const LABEL_ALWAYS_BELOW = 60;
const LABEL_ZOOM_FACTOR = 2.5;

interface Colors { note: string; paper: string; missing: string; edge: string; edgeHot: string; fg: string; dim: string; halo: string; citations: Record<CitationKind, string> }

function readColors(): Colors {
  const cs = getComputedStyle(document.documentElement);
  const v = (name: string, fallback: string) => cs.getPropertyValue(name).trim() || fallback;
  return {
    note: v("--color-kind-note", "#9a8cff"),
    paper: v("--color-kind-paper", "#5db5e8"),
    missing: v("--color-faint", "#596478"),
    edge: v("--color-line-strong", "#2f3a4a"),
    edgeHot: v("--color-accent", "#9a8cff"),
    fg: v("--color-fg", "#d9dfe8"),
    dim: v("--color-dim", "#8b96a8"),
    halo: v("--color-surface", "#10141a"),
    citations: {
      cites: v("--color-kind-paper", "#5db5e8"),
      extends: v("--color-accent", "#9a8cff"),
      benchmarks: v("--color-ok", "#61c79b"),
      contradicts: v("--color-err", "#f0706d"),
    },
  };
}

const scopeKey = (s: GraphScope) => (s.type === "local" ? `local:${s.note}:${s.depth}` : s.type);

/** Legend entry of the library graph: one per workspace that has nodes. */
interface Legend { workspace: string | null; label: string; color: string }

interface Props { leafId: string; scope: GraphScope; citations?: CitationGraph }

export default function GraphPane({ leafId, scope, citations }: Props) {
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const model = useRef<GraphModel | null>(null);
  const directed = useRef<CitationGraph["edges"] | undefined>(undefined);
  const cam = useRef<Camera>({ x: 0, y: 0, zoom: 1 });
  const fitZoom = useRef(1);
  const size = useRef({ w: 0, h: 0 });
  const hover = useRef(-1);
  const hot = useRef<Uint8Array | null>(null);
  const colors = useRef<Colors | null>(null);
  const raf = useRef(0);
  const pendingFit = useRef(true);
  const seq = useRef(0);
  /** Library graph: node colour per workspace (`""` = the open one) and cross-workspace edges. */
  const wsColors = useRef<Map<string, string> | null>(null);
  const cross = useRef<Uint8Array | null>(null);
  const theme = useTheme((s) => s.theme);
  const recents = useWorkspace((s) => s.recents);
  const current = useWorkspace((s) => s.current);
  const subjects = useSubjects((s) => s.subjects);
  const [legend, setLegend] = useState<Legend[]>([]);
  const library = scope.type === "library" && !citations;
  const lastNote = usePanes((s) => s.lastNoteId);
  const [info, setInfo] = useState<{ nodes: number; edges: number; truncated: boolean } | null>(null);
  const [loading, setLoading] = useState(true);
  const key = scopeKey(scope);

  const draw = useCallback(() => {
    const cv = canvas.current;
    const m = model.current;
    const ctx = cv?.getContext("2d");
    if (!cv || !ctx) return;
    const { w, h } = size.current;
    const dpr = window.devicePixelRatio || 1;
    const pw = Math.max(1, Math.round(w * dpr));
    const ph = Math.max(1, Math.round(h * dpr));
    if (cv.width !== pw || cv.height !== ph) {
      cv.width = pw;
      cv.height = ph;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    if (!m || m.n === 0) return;
    const c = (colors.current ??= readColors());
    const { x: cx, y: cy, zoom } = cam.current;
    const ox = w / 2 - cx * zoom;
    const oy = h / 2 - cy * zoom;
    const hv = hover.current;
    const marks = hot.current;
    const dimOthers = hv >= 0;

    // edges: plain ones in one path per style, incident ones on top in the accent colour
    const margin = 12;
    const crossing = cross.current;
    const pass = (hotPass: boolean, style: number, crossPass = false) => {
      ctx.beginPath();
      let any = false;
      for (let k = 0; k < m.esrc.length; k++) {
        if (!hotPass && (crossing?.[k] === 1) !== crossPass) continue;
        if ((m.ekind[k] === 1 ? 1 : 0) !== style && !hotPass && !crossPass) continue;
        const a = m.esrc[k]!, b = m.edst[k]!;
        const isHot = hv >= 0 && (a === hv || b === hv);
        if (isHot !== hotPass) continue;
        const x1 = m.xs[a]! * zoom + ox, y1 = m.ys[a]! * zoom + oy;
        const x2 = m.xs[b]! * zoom + ox, y2 = m.ys[b]! * zoom + oy;
        if ((x1 < -margin && x2 < -margin) || (x1 > w + margin && x2 > w + margin) || (y1 < -margin && y2 < -margin) || (y1 > h + margin && y2 > h + margin)) continue;
        ctx.moveTo(x1, y1);
        ctx.lineTo(x2, y2);
        any = true;
      }
      return any;
    };
    if (directed.current) {
      for (const kind of Object.keys(c.citations) as CitationKind[]) {
        ctx.beginPath();
        ctx.strokeStyle = c.citations[kind];
        for (const edge of directed.current) {
          if (edge.kind !== kind) continue;
          const x1 = m.xs[edge.source]! * zoom + ox, y1 = m.ys[edge.source]! * zoom + oy;
          const x2 = m.xs[edge.target]! * zoom + ox, y2 = m.ys[edge.target]! * zoom + oy;
          if ((x1 < -12 && x2 < -12) || (x1 > w + 12 && x2 > w + 12) || (y1 < -12 && y2 < -12) || (y1 > h + 12 && y2 > h + 12)) continue;
          const distance = Math.hypot(x2 - x1, y2 - y1);
          const end = m.radius[edge.target]! + 2;
          if (distance < end + m.radius[edge.source]!) continue;
          const dx = (x2 - x1) / distance, dy = (y2 - y1) / distance;
          const px = x2 - dx * end, py = y2 - dy * end;
          ctx.moveTo(x1, y1); ctx.lineTo(px, py);
          ctx.lineTo(px - 7 * dx + 3 * dy, py - 7 * dy - 3 * dx);
          ctx.moveTo(px, py);
          ctx.lineTo(px - 7 * dx - 3 * dy, py - 7 * dy + 3 * dx);
        }
        ctx.globalAlpha = 0.62;
        ctx.lineWidth = 1.2;
        ctx.stroke();
      }
    } else {
    ctx.lineWidth = 1;
    ctx.strokeStyle = c.edge;
    ctx.globalAlpha = dimOthers ? 0.25 : 0.7;
    ctx.setLineDash([]);
    if (pass(false, 0)) ctx.stroke();
    ctx.setLineDash([3, 3]);
    if (pass(false, 1)) ctx.stroke();
    ctx.setLineDash([]);
    if (crossing) {
      // links between subjects stand out from links inside one
      ctx.strokeStyle = c.edgeHot;
      ctx.globalAlpha = dimOthers ? 0.2 : 0.55;
      ctx.lineWidth = 1.2;
      if (pass(false, 0, true)) ctx.stroke();
      ctx.lineWidth = 1;
    }
    if (hv >= 0) {
      ctx.globalAlpha = 1;
      ctx.strokeStyle = c.edgeHot;
      ctx.lineWidth = 1.4;
      if (pass(true, 0)) ctx.stroke();
    }
    }

    // nodes: batched by (kind, dimmed)
    const fills: string[] = [c.note, c.paper, c.missing];
    const byWs = wsColors.current;
    const noteFills = byWs ? [...new Set(byWs.values())] : [c.note];
    const fillOf = (i: number) => (byWs ? byWs.get(m.data.nodes[i]!.workspace ?? "") ?? c.note : c.note);
    let visible = 0;
    const groups: [number, string][] = [...noteFills.map((f): [number, string] => [0, f]), [1, c.paper], [2, c.missing]];
    for (const [kind, fill] of groups) {
      for (let dimmed = 0; dimmed < 2; dimmed++) {
        ctx.beginPath();
        let any = false;
        for (let i = 0; i < m.n; i++) {
          if (m.kind[i] !== kind) continue;
          if (kind === 0 && fillOf(i) !== fill) continue;
          const isDim = dimOthers && !marks?.[i];
          if ((isDim ? 1 : 0) !== dimmed) continue;
          const sx = m.xs[i]! * zoom + ox, sy = m.ys[i]! * zoom + oy;
          const r = m.radius[i]!;
          if (sx < -r || sx > w + r || sy < -r || sy > h + r) continue;
          if (kind === 0 && dimmed === 0) visible++;
          ctx.moveTo(sx + r, sy);
          ctx.arc(sx, sy, r, 0, Math.PI * 2);
          any = true;
        }
        if (!any) continue;
        ctx.globalAlpha = dimmed ? 0.3 : 1;
        if (kind === 2) {
          ctx.strokeStyle = fills[kind]!;
          ctx.lineWidth = 1.3;
          ctx.stroke();
        } else {
          ctx.fillStyle = fill;
          ctx.fill();
        }
      }
    }
    ctx.globalAlpha = 1;
    if (hv >= 0) {
      const r = m.radius[hv]!;
      ctx.beginPath();
      ctx.arc(m.xs[hv]! * zoom + ox, m.ys[hv]! * zoom + oy, r + 3, 0, Math.PI * 2);
      ctx.strokeStyle = c.edgeHot;
      ctx.lineWidth = 1.5;
      ctx.stroke();
    }

    // labels: everything above the zoom threshold, otherwise only the hovered node and its neighbours
    const labelAll = m.n <= LABEL_ALWAYS_BELOW || zoom >= fitZoom.current * LABEL_ZOOM_FACTOR || visible <= LABEL_ALWAYS_BELOW;
    if (labelAll || hv >= 0) {
      ctx.font = "11px Inter, system-ui, sans-serif";
      ctx.textBaseline = "middle";
      ctx.lineJoin = "round";
      ctx.lineWidth = 3;
      let drawn = 0;
      for (let i = 0; i < m.n && drawn < LABEL_CAP; i++) {
        const isMarked = marks?.[i] === 1;
        if (!labelAll && !isMarked) continue;
        const sx = m.xs[i]! * zoom + ox, sy = m.ys[i]! * zoom + oy;
        if (sx < -40 || sx > w + 40 || sy < -10 || sy > h + 10) continue;
        const nd = m.data.nodes[i]!;
        const text = nd.title.length > 28 ? `${nd.title.slice(0, 27)}…` : nd.title;
        const tx = sx + m.radius[i]! + 4;
        ctx.globalAlpha = dimOthers && !isMarked ? 0.35 : 1;
        ctx.strokeStyle = c.halo;
        ctx.strokeText(text, tx, sy);
        ctx.fillStyle = i === hv ? c.fg : c.dim;
        ctx.fillText(text, tx, sy);
        drawn++;
      }
      ctx.globalAlpha = 1;
    }
  }, []);

  const render = useCallback(() => {
    if (raf.current) return;
    raf.current = requestAnimationFrame(() => {
      raf.current = 0;
      draw();
    });
  }, [draw]);

  const fit = useCallback(() => {
    const m = model.current;
    const { w, h } = size.current;
    if (!m || w <= 0 || h <= 0) return;
    cam.current = fitBounds(boundsOfXY(m.xs, m.ys), size.current, 48);
    fitZoom.current = cam.current.zoom;
    pendingFit.current = false;
    render();
  }, [render]);

  // load / reload the graph
  const load = useCallback(
    async (refit: boolean) => {
      const mine = ++seq.current;
      try {
        const data: GraphData = citations ? {
          nodes: citations.nodes,
          edges: citations.edges.map(({ source, target }) => ({ source, target, kind: "cite" })),
          truncated: citations.truncated,
        } : await graphQuery(scope);
        if (mine !== seq.current) return;
        const m = buildGraphModel(data);
        model.current = m;
        directed.current = citations?.edges;
        cross.current = scope.type === "library" && !citations
          ? Uint8Array.from(m.esrc, (a, k) => ((data.nodes[a]?.workspace ?? null) !== (data.nodes[m.edst[k]!]?.workspace ?? null) ? 1 : 0))
          : null;
        hot.current = new Uint8Array(m.n);
        hover.current = -1;
        setInfo({ nodes: m.n, edges: m.esrc.length, truncated: data.truncated });
        setLoading(false);
        if (refit || pendingFit.current) {
          pendingFit.current = true;
          fit();
        } else render();
      } catch (e) {
        if (mine === seq.current) {
          setLoading(false);
          reportError(e);
        }
      }
    },
    // scope identity is its key; the object may be re-created on every pane update
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [key, citations, fit, render],
  );

  useEffect(() => {
    setLoading(true);
    pendingFit.current = true;
    void load(true);
    let timer: ReturnType<typeof setTimeout> | undefined;
    const off = subscribeApp((e) => {
      if (e.type === "graph-fit") {
        if (e.leafId === leafId) fit();
        return;
      }
      if (citations) return; // The literature pane handles requery and filters.
      if (e.type === "saved") return; // the indexer reports it as "index" shortly after
      clearTimeout(timer);
      timer = setTimeout(() => void load(false), REQUERY_DEBOUNCE_MS);
    });
    return () => {
      off();
      clearTimeout(timer);
      seq.current++;
    };
  }, [load, fit, leafId, citations]);

  // local graphs follow the last focused note pane
  useEffect(() => {
    if (scope.type === "local" && lastNote && lastNote !== scope.note) {
      usePanes.getState().setGraphScope(leafId, { type: "local", note: lastNote, depth: scope.depth });
    }
  }, [scope, lastNote, leafId]);

  // theme tokens changed
  useEffect(() => {
    colors.current = null;
    render();
  }, [theme, render]);

  // library graph: one colour per workspace (its subject's colour when it has one)
  useEffect(() => {
    if (!library) {
      wsColors.current = null;
      setLegend([]);
      render();
      return;
    }
    const ownSubject = current ? subjectOf(current.config, subjects) : null;
    const ownLabel = ownSubject?.name ?? current?.config.name ?? "This workspace";
    const entries: Legend[] = [{ workspace: null, label: ownLabel, color: ownSubject?.color ?? subjectColor(ownLabel, subjects)! }];
    for (const w of recents) {
      if (w.id === current?.id) continue;
      const tag = workspaceTag(w.id, recents, subjects);
      if (tag) entries.push({ workspace: w.id, label: tag.label, color: tag.color ?? subjectColor(tag.label, subjects)! });
    }
    wsColors.current = new Map(entries.map((e) => [e.workspace ?? "", e.color]));
    const present = new Set((model.current?.data.nodes ?? []).map((n) => n.workspace ?? ""));
    setLegend(entries.filter((e) => present.has(e.workspace ?? "")));
    render();
  }, [library, recents, subjects, current, render, info]);

  // size + pointer interaction
  useEffect(() => {
    const el = wrap.current;
    const cv = canvas.current;
    if (!el || !cv) return;
    const measure = () => {
      const r = el.getBoundingClientRect();
      size.current = { w: Math.max(0, Math.floor(r.width)), h: Math.max(0, Math.floor(r.height)) };
      cv.style.width = `${size.current.w}px`;
      cv.style.height = `${size.current.h}px`;
      if (pendingFit.current && model.current) fit();
      else render();
    };
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    measure();

    let drag: { x: number; y: number; startX: number; startY: number; moved: boolean } | null = null;
    const local = (e: { clientX: number; clientY: number }) => {
      const r = cv.getBoundingClientRect();
      return { x: e.clientX - r.left, y: e.clientY - r.top };
    };
    const setHover = (i: number) => {
      const m = model.current;
      const marks = hot.current;
      if (!m || !marks || i === hover.current) return;
      const prev = hover.current;
      if (prev >= 0) {
        marks[prev] = 0;
        for (let k = m.adjStart[prev]!; k < m.adjStart[prev + 1]!; k++) marks[m.adj[k]!] = 0;
      }
      hover.current = i;
      if (i >= 0) {
        marks[i] = 1;
        for (let k = m.adjStart[i]!; k < m.adjStart[i + 1]!; k++) marks[m.adj[k]!] = 1;
      }
      cv.style.cursor = i >= 0 ? "pointer" : drag ? "grabbing" : "grab";
      render();
    };
    const onDown = (e: PointerEvent) => {
      if (e.button !== 0) return;
      cv.setPointerCapture(e.pointerId);
      cv.focus();
      const p = local(e);
      drag = { x: p.x, y: p.y, startX: p.x, startY: p.y, moved: false };
    };
    const onMove = (e: PointerEvent) => {
      const p = local(e);
      if (drag) {
        if (!drag.moved && Math.hypot(p.x - drag.startX, p.y - drag.startY) > CLICK_SLOP_PX) {
          drag.moved = true;
          setHover(-1);
          cv.style.cursor = "grabbing";
        }
        if (drag.moved) {
          cam.current = panBy(cam.current, p.x - drag.x, p.y - drag.y);
          drag.x = p.x;
          drag.y = p.y;
          render();
        }
        return;
      }
      const m = model.current;
      if (m) setHover(hitNode(m, cam.current, size.current, p.x, p.y));
    };
    const onUp = (e: PointerEvent) => {
      const d = drag;
      drag = null;
      if (cv.hasPointerCapture(e.pointerId)) cv.releasePointerCapture(e.pointerId);
      cv.style.cursor = hover.current >= 0 ? "pointer" : "grab";
      const m = model.current;
      if (!d || d.moved || !m) return;
      const p = local(e);
      const i = hitNode(m, cam.current, size.current, p.x, p.y);
      if (i < 0) return;
      const node = m.data.nodes[i]!;
      if (node.kind === "note" && node.workspace) void openNoteIn(node.workspace, node.id);
      else if (node.kind === "note") void usePanes.getState().openNoteBeside(node.id, leafId);
      else if (node.kind === "paper") usePanes.getState().showLiterature({ type: "paper", key: node.id.replace(/^@/, "") });
      else offerCreate(node.title || splitTarget(node.id).page || node.id);
    };
    const onLeave = () => {
      if (!drag) setHover(-1);
    };
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const p = local(e);
      const dy = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
      cam.current = zoomAround(cam.current, size.current, Math.exp(-dy * 0.0016), p.x, p.y);
      render();
    };
    cv.addEventListener("pointerdown", onDown);
    cv.addEventListener("pointermove", onMove);
    cv.addEventListener("pointerup", onUp);
    cv.addEventListener("pointerleave", onLeave);
    cv.addEventListener("wheel", onWheel, { passive: false });
    cv.style.cursor = "grab";
    return () => {
      ro.disconnect();
      cv.removeEventListener("pointerdown", onDown);
      cv.removeEventListener("pointermove", onMove);
      cv.removeEventListener("pointerup", onUp);
      cv.removeEventListener("pointerleave", onLeave);
      cv.removeEventListener("wheel", onWheel);
      cancelAnimationFrame(raf.current);
      raf.current = 0;
    };
  }, [fit, render, leafId]);

  const onKey = (e: React.KeyboardEvent) => {
    const { w, h } = size.current;
    if (e.key === "f" && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      fit();
    } else if (e.key === "+" || e.key === "=" || e.key === "-") {
      e.preventDefault();
      cam.current = zoomAround(cam.current, size.current, e.key === "-" ? 1 / 1.25 : 1.25, w / 2, h / 2);
      render();
    }
  };

  return (
    <div ref={wrap} className="relative h-full w-full overflow-hidden bg-surface">
      <canvas
        ref={canvas}
        tabIndex={0}
        role="img"
        aria-label={citations ? "Paper citation graph" : scope.type === "library" ? "Library knowledge graph" : scope.type === "global" ? "Global knowledge graph" : "Local knowledge graph"}
        onKeyDown={onKey}
        className="block touch-none"
      />
      <div className="pointer-events-none absolute bottom-2 left-3 flex flex-col gap-0.5 font-mono text-2xs tabular-nums text-faint">
        {info && (
          <span>
            {info.nodes.toLocaleString()} nodes {"·"} {info.edges.toLocaleString()} edges
          </span>
        )}
        {info?.truncated && <span className="text-warn">Truncated: only the best-connected nodes are shown</span>}
        <span>drag to pan {"·"} wheel to zoom {"·"} f to fit</span>
      </div>
      {!citations && scope.type !== "local" && (
        <div role="radiogroup" aria-label="Graph scope" className="absolute right-3 top-2 flex overflow-hidden rounded-md border border-line-strong bg-raised text-xs">
          {([["global", "This workspace"], ["library", "Whole library"]] as const).map(([type, label]) => (
            <button key={type} type="button" role="radio" aria-checked={scope.type === type}
              onClick={() => scope.type !== type && usePanes.getState().setGraphScope(leafId, { type })}
              className={`px-2.5 py-1 ${scope.type === type ? "bg-accent-dim text-fg" : "text-dim hover:bg-hover hover:text-fg"}`}>
              {label}
            </button>
          ))}
        </div>
      )}
      {library && legend.length > 1 && (
        <ul aria-label="Workspaces in the graph" className="pointer-events-none absolute bottom-2 right-3 flex max-w-[45%] flex-wrap justify-end gap-x-3 gap-y-0.5 text-2xs text-dim">
          {legend.map((e) => (
            <li key={e.workspace ?? ""} className="flex items-center gap-1">
              <span className="size-2 rounded-full" style={{ backgroundColor: e.color }} aria-hidden="true" />
              {e.label}
            </li>
          ))}
        </ul>
      )}
      {!loading && info && info.nodes === 0 && (
        <p className="absolute inset-0 flex items-center justify-center text-sm text-faint">{citations ? "Import papers to see their citation graph." : "No links to draw yet. Link notes with [[wikilinks]] and they appear here."}</p>
      )}
      {loading && <p className="absolute left-3 top-2 text-sm text-faint">Loading graph{"…"}</p>}
    </div>
  );
}
