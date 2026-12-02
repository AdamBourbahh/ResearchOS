import { useVirtualizer } from "@tanstack/react-virtual";
import { useCallback, useEffect, useRef, useState } from "react";
import type { SheetFile } from "../../bindings/SheetFile";
import type { SheetEdit } from "../../bindings/SheetEdit";
import type { SheetOrder } from "../../bindings/SheetOrder";
import { exportSheetParquet, openSheet, saveSheet, sheetChart, sheetPage } from "../../ipc/data";
import type { Series } from "../../ipc/binary";
import { toIpcError } from "../../ipc/core";
import { Alert, button, input, toolbar, useRequest } from "../literature/shared";

const ROWS = 50;
const COLS = 16;
const ROW_HEIGHT = 35;
const EMPTY_ORDER: SheetOrder = { filter: "", filterColumn: null, sortColumn: null, descending: false };

function letter(n: number) {
  let step = n + 1;
  let name = "";
  while (step > 0) {
    step -= 1;
    name = String.fromCharCode(65 + step % 26) + name;
    step = Math.floor(step / 26);
  }
  return name;
}

function caption(file: SheetFile, col: number) {
  return file.headers[col] || letter(col);
}

interface SheetViewProps {
  /** Open this workspace CSV as soon as it is set (Files pane preview / "open as sheet"). */
  initialPath?: string | null;
  /** Called once `initialPath` has been handed to the loader. */
  onOpened?: () => void;
}

export function SheetView({ initialPath = null, onOpened }: SheetViewProps = {}) {
  const [file, setFile] = useState<SheetFile | null>(null);
  const [order, setOrder] = useState(EMPTY_ORDER);
  const [offset, setOffset] = useState(0);
  const [backStack, setBackStack] = useState<number[]>([]);
  const [column, setColumn] = useState(0);
  const [chart, setChart] = useState<number | null>(null);
  const [drafts, setDrafts] = useState<Record<string, SheetEdit>>({});
  const [editing, setEditing] = useState<{ row: number; column: number; value: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const scroll = useRef<HTMLDivElement>(null);
  const changes = Object.values(drafts);
  const load = useCallback(async () => file ? {
    page: await sheetPage({ path: file.path, revision: file.revision, order, offset, limit: ROWS, column }),
    revision: file.revision, offset, column, order, path: file.path,
  } : null, [file, order, offset, column]);
  const response = useRequest(load, 120);
  const current = response.value;
  const page = current?.revision === file?.revision && current?.path === file?.path
    && current?.column === column && current.offset === offset && current.order === order ? current.page : null;
  const virtual = useVirtualizer({
    count: page?.rows.length ?? 0,
    getScrollElement: () => scroll.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 10,
  });

  useEffect(() => {
    if (!initialPath) return;
    void pick(initialPath);
    onOpened?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- open once per requested path
  }, [initialPath]);

  function resetView() {
    setOffset(0);
    setBackStack([]);
    setEditing(null);
    if (scroll.current) scroll.current.scrollTop = 0;
  }

  function updateOrder(values: Partial<SheetOrder>) {
    resetView();
    setOrder((previous) => ({ ...previous, ...values }));
  }

  async function pick(path?: string) {
    if (changes.length && !window.confirm("Discard your unsaved cell edits?")) return;
    setBusy(true);
    setError("");
    setMessage("");
    try {
      const selected = await openSheet(path);
      if (!selected) return;
      setFile(selected);
      setOrder(EMPTY_ORDER);
      setDrafts({});
      setColumn(0);
      setChart(null);
      resetView();
    } catch (e) {
      setError(toIpcError(e).message);
    } finally {
      setBusy(false);
    }
  }

  function keepEdit() {
    if (!editing) return;
    if (new TextEncoder().encode(editing.value).length > 2_048) {
      setError("A cell edit can contain up to 2 KiB.");
      return;
    }
    if (changes.length >= 500 && !drafts[`${editing.row}:${editing.column}`]) {
      setError("Save your current edits before editing more cells.");
      return;
    }
    setDrafts((existing) => ({ ...existing, [`${editing.row}:${editing.column}`]: editing }));
    setEditing(null);
    setError("");
    setMessage("");
  }

  async function exportParquet() {
    if (!file || changes.length) return;
    setBusy(true);
    setError("");
    setMessage("");
    try {
      setMessage(`Parquet saved to ${await exportSheetParquet(file)}.`);
    } catch (e) {
      setError(toIpcError(e).message);
    } finally {
      setBusy(false);
    }
  }

  async function save() {
    if (!file || changes.length === 0 || editing) return;
    setBusy(true);
    setError("");
    setMessage("");
    try {
      const updated = await saveSheet(file, changes);
      setFile(updated);
      setDrafts({});
      setMessage("CSV saved.");
    } catch (e) {
      setError(toIpcError(e).message);
    } finally {
      setBusy(false);
    }
  }

  const total = page?.total ?? 0;
  const nextRow = offset + (page?.rows.length ?? 0);
  useEffect(() => {
    if (page && offset && offset >= page.total) {
      setOffset(0);
      setBackStack([]);
    }
  }, [page, offset]);
  const shownColumns = file?.headers.slice(column, column + COLS) ?? [];
  const template = `4rem repeat(${shownColumns.length}, minmax(9rem, 1fr))`;
  return (
    <section className="flex h-full min-h-0 flex-col" aria-label="CSV spreadsheet">
      <div className={toolbar}>
        <button type="button" className={button} disabled={busy || Boolean(editing)} onClick={() => void pick()}>Open CSV or Parquet…</button>
        {file && <>
          <span className="min-w-0 flex-1 truncate font-mono text-xs text-dim" title={file.path}>{file.path}</span>
          <button type="button" className={button} disabled={busy || Boolean(editing)} onClick={() => void pick(file.path)}>Reload</button>
          <button type="button" className={`${button} border-accent text-accent`} disabled={busy || Boolean(editing) || !changes.length} onClick={() => void save()}>
            Save changes{changes.length ? ` (${changes.length})` : ""}
          </button>
          <button type="button" className={button} title={changes.length ? "Save your changes first" : "Write this table as a Parquet file next to it"}
            disabled={busy || Boolean(editing) || changes.length > 0} onClick={() => void exportParquet()}>Export Parquet</button>
        </>}
        {busy && <span aria-live="polite" className="text-xs text-dim">Working…</span>}
      </div>
      <Alert message={error || response.error} />
      {message && <p role="status" className="px-3 py-1 text-xs text-ok">{message}</p>}
      {!file ? (
        <div className="max-w-[35rem] p-5 text-sm text-dim">
          <h2 className="mb-1 text-base font-semibold text-fg">Open a workspace CSV or Parquet file</h2>
          <p>Use the first row as the column headers. Select a cell to edit it. A Parquet file opens as a CSV copy next to it.</p>
        </div>
      ) : (
        <>
          <div className={toolbar}>
            <input aria-label="Filter CSV rows" placeholder="Filter rows" className={`${input} w-40`} value={order.filter}
              maxLength={256} disabled={Boolean(editing)} onChange={(e) => updateOrder({ filter: e.target.value })} />
            <select aria-label="Filter CSV column" className={`${input} max-w-36`} value={order.filterColumn ?? ""}
              disabled={Boolean(editing)} onChange={(e) => updateOrder({ filterColumn: e.target.value === "" ? null : Number(e.target.value) })}>
              <option value="">All columns</option>
              {file.headers.map((_, i) => <option key={i} value={i}>{caption(file, i)}</option>)}
            </select>
            <select aria-label="Quick chart column" className={`${input} max-w-36`} value={chart ?? ""}
              onChange={(e) => setChart(e.target.value === "" ? null : Number(e.target.value))}>
              <option value="">Quick chart…</option>
              {file.headers.map((_, i) => <option key={i} value={i}>{caption(file, i)}</option>)}
            </select>
            <details className="text-xs text-dim">
              <summary className="cursor-pointer">Formulas</summary>
              <p className="mt-1">Use <code>=B2*C2</code> or <code>=SUM(B2:D2)</code>. References use the original CSV row.</p>
            </details>
          </div>
          <div className="flex min-h-0 min-w-0 flex-1 flex-col min-[75rem]:flex-row">
            <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
              <div ref={scroll} className="min-h-0 flex-1 overflow-auto"
                role="table" aria-label="CSV rows" aria-rowcount={total + 1} aria-colcount={file.headers.length + 1}>
                <div style={{ minWidth: `${4 + 9 * shownColumns.length}rem` }}>
                  <div role="row" style={{ gridTemplateColumns: template }} className="sticky top-0 z-10 grid border-b border-line-strong bg-raised">
                    <span role="columnheader" className="px-2 py-2 text-right font-mono text-xs text-dim">Row</span>
                    {shownColumns.map((_, i) => {
                      const col = i + column;
                      const active = order.sortColumn === col;
                      return <div key={col} role="columnheader" aria-sort={active ? order.descending ? "descending" : "ascending" : "none"}>
                        <button type="button" className="flex w-full items-center gap-2 px-2 py-1.5 text-left hover:bg-hover"
                          disabled={Boolean(editing)} onClick={() => updateOrder({ sortColumn: col, descending: active && !order.descending })}>
                          <span className="font-mono text-2xs text-dim">{letter(col)}</span>
                          <span className="min-w-0 truncate text-sm font-medium">{caption(file, col)}</span>
                          {active && <span aria-hidden="true" className="text-accent">{order.descending ? "↓" : "↑"}</span>}
                        </button>
                      </div>;
                    })}
                  </div>
                  {page && <div role="rowgroup" style={{ height: virtual.getTotalSize(), position: "relative" }}>
                    {virtual.getVirtualItems().map((item) => {
                      const row = page.rows[item.index];
                      if (!row) return null;
                      return <div role="row" aria-rowindex={offset + item.index + 2} key={row.row}
                        className="absolute inset-x-0 top-0 grid border-b border-line text-sm odd:bg-bg/40"
                        style={{ height: item.size, transform: `translateY(${item.start}px)`, gridTemplateColumns: template }}>
                        <span role="cell" className="border-r border-line px-2 py-2 text-right font-mono text-xs text-dim">{row.row + 2}</span>
                        {row.values.map((raw, i) => {
                          const col = column + i;
                          const address = letter(col) + (row.row + 2);
                          const draft = drafts[`${row.row}:${col}`];
                          return <div role="cell" key={col} className="min-w-0 border-r border-line">
                            <button type="button" title={draft?.value ?? raw} aria-label={`Edit cell ${address}`}
                              disabled={busy || Boolean(editing) || new TextEncoder().encode(raw).length > 2_048}
                              className={`block h-full w-full truncate px-2 text-left tabular-nums hover:bg-hover ${draft ? "bg-accent-dim text-accent" : row.computed[i]?.startsWith("#") ? "text-err" : ""}`}
                              onClick={() => setEditing({ row: row.row, column: col, value: draft?.value ?? raw })}>{draft?.value ?? row.computed[i] ?? raw}</button>
                          </div>;
                        })}
                      </div>;
                    })}
                  </div>}
                </div>
                {!page && !response.error && <p role="status" className="p-3 text-xs text-dim">Loading rows…</p>}
                {page && total === 0 && <p className="p-3 text-sm text-dim">No matching rows.</p>}
              </div>
              <div className="flex shrink-0 flex-wrap items-center gap-2 border-t border-line px-3 py-1.5 text-xs text-dim">
                <button type="button" className={button} disabled={offset === 0 || Boolean(editing)} onClick={() => {
                  setOffset(backStack.at(-1) ?? 0); setBackStack(backStack.slice(0, -1));
                }}>Previous</button>
                <span aria-live="polite">{total ? `${offset + 1}–${nextRow} of ${total}` : "0 rows"}</span>
                <button type="button" className={button} disabled={nextRow >= total || Boolean(editing)} onClick={() => {
                  setBackStack([...backStack, offset]); setOffset(nextRow);
                }}>Next</button>
                {file.headers.length > COLS && <>
                  <button type="button" className={button} disabled={column === 0 || Boolean(editing)} onClick={() => { setColumn(column - COLS); resetView(); }}>Previous columns</button>
                  <span>{letter(column)}–{letter(Math.min(file.headers.length, column + COLS) - 1)}</span>
                  <button type="button" className={button} disabled={column + COLS >= file.headers.length || Boolean(editing)} onClick={() => { setColumn(column + COLS); resetView(); }}>Next columns</button>
                </>}
              </div>
            </div>
            {chart !== null && <QuickChart file={file} column={chart} close={() => setChart(null)} />}
          </div>
          {editing && <form className="flex shrink-0 items-center gap-2 border-t border-line-strong bg-raised px-3 py-2"
            onSubmit={(e) => { e.preventDefault(); keepEdit(); }}
            onKeyDown={(e) => { if (e.key === "Escape") setEditing(null); }}>
            <label htmlFor="sheet-edit" className="font-mono text-xs text-accent">{letter(editing.column)}{editing.row + 2}</label>
            <textarea autoFocus id="sheet-edit" aria-label="CSV cell value" rows={2} className={`${input} flex-1 resize-none font-mono`}
              onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); keepEdit(); } }}
              value={editing.value} onChange={(e) => setEditing({ ...editing, value: e.target.value })} />
            <button type="submit" className={button}>Apply cell</button>
            <button type="button" className={button} onClick={() => setEditing(null)}>Cancel</button>
          </form>}
        </>
      )}
    </section>
  );
}

function QuickChart({ file, column, close }: { file: SheetFile; column: number; close: () => void }) {
  const load = useCallback(() => sheetChart(file, column), [file, column]);
  const { value, error, pending } = useRequest(load);
  return <aside aria-label="CSV column chart" className="w-full shrink-0 border-t border-line bg-bg p-3 min-[75rem]:w-60 min-[75rem]:border-t-0 min-[75rem]:border-l">
    <div className="mb-2 flex items-center justify-between gap-2">
      <h3 className="truncate text-sm font-medium">{caption(file, column)}</h3>
      <button type="button" className={button} onClick={close}>Close chart</button>
    </div>
    <Alert message={error} />
    {pending ? <p role="status" className="text-xs text-dim">Reading column…</p>
      : value && value.y.length ? <MiniPlot series={value} />
      : !error && <p className="text-xs text-dim">No numeric values in this column.</p>}
  </aside>;
}

function MiniPlot({ series }: { series: Series }) {
  const node = useRef<HTMLCanvasElement>(null);
  const min = Math.min(...series.y);
  const max = Math.max(...series.y);
  useEffect(() => {
    const canvas = node.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    const { width, height } = canvas;
    const style = getComputedStyle(canvas);
    ctx.clearRect(0, 0, width, height);
    ctx.strokeStyle = style.getPropertyValue("--color-line-strong");
    ctx.beginPath();
    ctx.moveTo(12, 12);
    ctx.lineTo(12, height - 12);
    ctx.lineTo(width - 12, height - 12);
    ctx.stroke();
    const first = series.x[0] ?? 2;
    const end = series.x.at(-1) ?? first;
    ctx.strokeStyle = style.getPropertyValue("--color-accent");
    ctx.lineWidth = 2;
    ctx.beginPath();
    series.y.forEach((value, i) => {
      const x = 12 + (((series.x[i] ?? first) - first) / (end - first || 1)) * (width - 24);
      const y = min === max ? height / 2 : height - 12 - (value - min) / (max - min) * (height - 24);
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
      if (series.y.length === 1) ctx.arc(x, y, 3, 0, 2 * Math.PI);
    });
    ctx.stroke();
  }, [series, min, max]);
  const number = new Intl.NumberFormat(undefined, { maximumSignificantDigits: 5 });
  return <>
    <canvas ref={node} width={280} height={110} className="h-[6.5rem] w-full" role="img"
      aria-label={`Column preview. Minimum ${number.format(min)}, maximum ${number.format(max)}.`} />
    <p className="text-2xs text-dim">{series.nSource} source rows · {series.y.length} plotted points</p>
  </>;
}
