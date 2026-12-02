import { useCallback, useEffect, useMemo, useState } from "react";
import type { NoteViewRow } from "../../bindings/NoteViewRow";
import { queryNoteViews } from "../../ipc/data";
import { subscribeApp } from "../../lib/bus";
import { leaves } from "../../lib/paneTree";
import { usePanes } from "../../stores/panes";
import { useWorkspace } from "../../stores/workspace";
import { Alert, button, input, toolbar, useRequest } from "../literature/shared";
import { Segmented } from "../Segmented";

const VIEWS = ["Table", "Board", "Calendar"] as const;
const LIMIT = 40;
const days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const monthFormat = new Intl.DateTimeFormat(undefined, { month: "long", year: "numeric", timeZone: "UTC" });

function monthOf(date: Date, utc = false) {
  const y = utc ? date.getUTCFullYear() : date.getFullYear();
  const m = (utc ? date.getUTCMonth() : date.getMonth()) + 1;
  return `${String(y).padStart(4, "0")}-${String(m).padStart(2, "0")}`;
}

function moveMonth(month: string, delta: number) {
  const date = new Date(`${month}-01T00:00:00Z`);
  date.setUTCMonth(date.getUTCMonth() + delta);
  return monthOf(date, true);
}

/** `folder` fixes the notes folder (Files pane views); without it the user picks one. */
export function NoteViews({ leafId, folder: fixedFolder, initialView = "Table" }: { leafId: string; folder?: string; initialView?: (typeof VIEWS)[number] }) {
  const notes = useWorkspace((s) => s.notes);
  const folders = useMemo(() => {
    const seen = new Set<string>();
    for (const note of notes) {
      const parts = note.path.split("/");
      parts.pop();
      let joined = "";
      for (const piece of parts) {
        joined = joined ? `${joined}/${piece}` : piece;
        seen.add(joined);
      }
    }
    return [...seen].sort((a, b) => a.localeCompare(b));
  }, [notes]);
  const [view, setView] = useState<(typeof VIEWS)[number]>(initialView);
  const [folder, setFolder] = useState(fixedFolder ?? "");
  const [filter, setFilter] = useState("");
  const [filterField, setFilterField] = useState("");
  const [sort, setSort] = useState<{ field: string | null; descending: boolean }>({ field: null, descending: false });
  const [group, setGroup] = useState("");
  const [date, setDate] = useState("");
  const [month, setMonth] = useState(() => monthOf(new Date()));
  const [offset, setOffset] = useState(0);
  const [revision, refresh] = useState(0);
  const [fields, setFields] = useState<string[]>([]);
  const groupKey = fields.includes(group) ? group : fields.find((f) => /^(status|estado|stage|category|categoría)$/i.test(f)) ?? fields[0] ?? "";
  const dateKey = fields.includes(date) ? date : fields.find((f) => /^(date|fecha|due|when|vencimiento)$/i.test(f)) ?? fields[0] ?? "";

  useEffect(() => subscribeApp((event) => {
    if (event.type === "saved" || (event.type === "index" && (event.paths === null || event.paths.some((p) => /\.md$/i.test(p) || !p.includes("."))))) {
      refresh((n) => n + 1);
    }
  }), []);

  const load = useCallback(async () => ({
    folder,
    result: await queryNoteViews({
      folder, filter, filterField: filterField || null,
      sortField: view === "Board" ? groupKey || null : view === "Calendar" ? dateKey || null : sort.field,
      descending: view === "Table" && sort.descending,
      dateField: view === "Calendar" && dateKey ? dateKey : null,
      month: view === "Calendar" && dateKey ? month : null,
      limit: LIMIT, offset,
    }),
  }), [folder, filter, filterField, groupKey, dateKey, month, view, offset, sort, revision]);
  const { value, error, pending } = useRequest(load, 130);
  const page = value?.folder === folder ? value.result : null;
  useEffect(() => {
    if (page) setFields(page.fields);
  }, [page]);
  useEffect(() => {
    if (page && offset > 0 && offset >= page.total && !pending) {
      setOffset(Math.max(0, Math.floor((page.total - 1) / LIMIT) * LIMIT));
    }
  }, [page, offset, pending]);

  function chooseFolder(value: string) {
    setFolder(value);
    setFields([]);
    setFilterField("");
    setSort({ field: null, descending: false });
    setGroup("");
    setDate("");
    setOffset(0);
  }
  useEffect(() => {
    if (fixedFolder !== undefined && fixedFolder !== folder) chooseFolder(fixedFolder);
    // follow the Files pane's folder only
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fixedFolder]);

  function chooseSort(field: string | null) {
    setSort((old) => ({ field, descending: old.field === field && !old.descending }));
    setOffset(0);
  }

  function open(row: NoteViewRow) {
    const panes = usePanes.getState();
    if (leaves(panes.root).length === 1) {
      panes.focus(leafId);
      panes.split("row");
      void panes.openNote(row.id);
    } else {
      void panes.openNoteBeside(row.id, leafId);
    }
  }

  const rows = page?.rows ?? [];
  const total = page?.total ?? 0;
  const columns = [...new Set([sort.field, filterField, ...fields].filter((f): f is string => Boolean(f)))].slice(0, 10);
  return (
    <section aria-label="Note views" className="flex h-full min-h-0 flex-col">
      <div className={toolbar}>
        <Segmented label="Note layout" options={VIEWS} value={view} onChange={(next) => { setView(next); setOffset(0); }} />
        {fixedFolder === undefined && <select aria-label="Notes folder" className={`${input} max-w-48`} value={folder} onChange={(e) => chooseFolder(e.target.value)}>
          <option value="">All folders</option>
          {folders.map((path) => <option key={path} value={path}>{path}</option>)}
        </select>}
        <input aria-label="Filter notes" className={`${input} w-36`} value={filter} maxLength={256} placeholder="Filter notes"
          onChange={(e) => { setFilter(e.target.value); setOffset(0); }} />
        {fields.length > 0 && <select aria-label="Filter note field" className={`${input} max-w-36`} value={filterField} onChange={(e) => { setFilterField(e.target.value); setOffset(0); }}>
          <option value="">All fields</option>
          {fields.map((field) => <option key={field}>{field}</option>)}
        </select>}
      </div>
      {view === "Table" && fields.length > 10 && <div className={toolbar}>
        <label className="flex items-center gap-2 text-xs text-dim">Sort by
          <select className={input} value={sort.field ?? ""} onChange={(e) => chooseSort(e.target.value || null)}>
            <option value="">Note title</option>
            {fields.map((field) => <option key={field}>{field}</option>)}
          </select>
        </label>
      </div>}
      {view === "Board" && fields.length > 0 && <div className={toolbar}>
        <label className="flex items-center gap-2 text-xs text-dim">Group by
          <select className={input} value={groupKey} onChange={(e) => { setGroup(e.target.value); setOffset(0); }}>
            {fields.map((field) => <option key={field}>{field}</option>)}
          </select>
        </label>
      </div>}
      {view === "Calendar" && fields.length > 0 && <div className={toolbar}>
        <label className="flex items-center gap-2 text-xs text-dim">Date field
          <select className={input} value={dateKey} onChange={(e) => { setDate(e.target.value); setOffset(0); }}>
            {fields.map((field) => <option key={field}>{field}</option>)}
          </select>
        </label>
        <button type="button" className={button} onClick={() => { setMonth(moveMonth(month, -1)); setOffset(0); }}>Previous month</button>
        <span className="text-sm font-medium">{monthFormat.format(new Date(`${month}-01T00:00:00Z`))}</span>
        <button type="button" className={button} onClick={() => { setMonth(moveMonth(month, 1)); setOffset(0); }}>Next month</button>
      </div>}
      <Alert message={error} />
      <div className="min-h-0 flex-1 overflow-auto" aria-busy={pending}>
        {pending ? <p role="status" className="p-3 text-xs text-dim">Loading note view…</p>
          : view !== "Table" && !fields.length ? <FrontmatterHelp />
          : view === "Calendar" && dateKey ? <Calendar month={month} date={dateKey} rows={rows} open={open} />
          : !rows.length && !error ? <p className="p-4 text-sm text-dim">No matching notes.</p>
          : view === "Board" ? <Board group={groupKey} rows={rows} open={open} />
          : <NoteTable rows={rows} columns={columns} sort={sort} chooseSort={chooseSort} open={open} />}
      </div>
      <footer className="flex shrink-0 items-center gap-2 border-t border-line px-3 py-1.5 text-xs text-dim">
        <button type="button" className={button} disabled={pending || !offset} onClick={() => setOffset(Math.max(0, offset - LIMIT))}>Previous</button>
        <span aria-live="polite">{total ? `${offset + 1}–${Math.min(offset + LIMIT, total)} of ${total} notes` : "0 notes"}</span>
        <button type="button" className={button} disabled={pending || offset + LIMIT >= total} onClick={() => setOffset(offset + LIMIT)}>Next</button>
      </footer>
    </section>
  );
}

function FrontmatterHelp() {
  return <div className="max-w-[35rem] p-5 text-sm text-dim">
    <p>Add YAML fields to the top of a note to group or schedule it here.</p>
    <pre className="mt-2 rounded border border-line bg-bg p-2 text-xs">{`---\nestado: En curso\nfecha: 2026-12-01\n---`}</pre>
  </div>;
}

function NoteTable({ rows, columns, sort, chooseSort, open }: {
  rows: NoteViewRow[];
  columns: string[];
  sort: { field: string | null; descending: boolean };
  chooseSort: (field: string | null) => void;
  open: (row: NoteViewRow) => void;
}) {
  return <table className="w-full border-separate border-spacing-0 text-left text-sm" aria-label="Notes by metadata">
    <thead className="sticky top-0 bg-raised">
      <tr>{[null, ...columns].map((field) => <th key={field ?? "note-title"} aria-sort={sort.field === field ? sort.descending ? "descending" : "ascending" : "none"} className="border-b border-line-strong px-3 py-2">
        <button type="button" className="whitespace-nowrap hover:text-accent" onClick={() => chooseSort(field)}>
          {field ?? "Note"} {sort.field === field && <span aria-hidden="true" className="text-accent">{sort.descending ? "↓" : "↑"}</span>}
        </button>
      </th>)}</tr>
    </thead>
    <tbody>{rows.map((row) => <tr key={row.id} className="hover:bg-hover">
      <th scope="row" className="min-w-36 border-b border-line px-3 py-2 font-medium">
        <button type="button" onClick={() => open(row)} title={row.path} className="text-left text-accent hover:underline">{row.title}</button>
      </th>
      {columns.map((field) => <td key={field} className="max-w-60 min-w-20 truncate border-b border-line px-3 py-2 tabular-nums text-dim" title={row.fields[field]}>{row.fields[field] ?? "—"}</td>)}
    </tr>)}</tbody>
  </table>;
}

function Board({ rows, group, open }: { rows: NoteViewRow[]; group: string; open: (row: NoteViewRow) => void }) {
  const sections = new Map<string | undefined, NoteViewRow[]>();
  for (const row of rows) {
    const value = row.fields[group];
    const existing = sections.get(value);
    if (existing) existing.push(row);
    else sections.set(value, [row]);
  }
  return <div aria-label="Note board" className="flex min-w-max items-start gap-3 p-3">
    {[...sections.entries()].map(([value, items]) => <section key={value === undefined ? "missing" : `value-${value}`} className="w-48 rounded border border-line bg-bg">
      <header className="flex items-center justify-between gap-2 border-b border-line px-2.5 py-2 text-sm">
        <h3 className="truncate font-medium" title={value}>{value ?? "Unassigned"}</h3>
        <span className="text-xs tabular-nums text-dim">{items.length}</span>
      </header>
      <ul className="space-y-1.5 p-2">{items.map((row) => <li key={row.id}>
        <button type="button" title={row.path} onClick={() => open(row)} className="w-full rounded border border-line bg-surface px-2 py-1.5 text-left text-sm hover:border-accent">{row.title}</button>
      </li>)}</ul>
    </section>)}
  </div>;
}

function Calendar({ month, date, rows, open }: { month: string; date: string; rows: NoteViewRow[]; open: (row: NoteViewRow) => void }) {
  const first = new Date(`${month}-01T00:00:00Z`);
  const next = new Date(`${moveMonth(month, 1)}-01T00:00:00Z`);
  const count = Math.round((next.getTime() - first.getTime()) / 86_400_000);
  const blanks = (first.getUTCDay() + 6) % 7;
  const total = Math.ceil((blanks + count) / 7) * 7;
  const notes = new Map<string, NoteViewRow[]>();
  for (const row of rows) {
    const key = row.fields[date]?.slice(0, 10);
    if (!key) continue;
    const current = notes.get(key);
    if (current) current.push(row);
    else notes.set(key, [row]);
  }
  return <div className="min-w-[34rem] p-3" aria-label="Note calendar">
    <div className="grid grid-cols-7 border-l border-t border-line">
      {days.map((day) => <span key={day} className="border-b border-r border-line bg-raised px-2 py-1.5 text-xs text-dim">{day}</span>)}
      {Array.from({ length: total }, (_, i) => {
        const day = i - blanks + 1;
        if (day < 1 || day > count) return <div aria-hidden="true" key={i} className="min-h-16 border-b border-r border-line bg-bg" />;
        const key = `${month}-${String(day).padStart(2, "0")}`;
        return <section key={i} aria-label={key} className="min-h-16 min-w-0 border-b border-r border-line p-1.5">
          <h3 className="mb-1 font-mono text-xs text-dim">{day}</h3>
          {(notes.get(key) ?? []).map((row) => <button key={row.id} type="button" title={row.title} onClick={() => open(row)}
            className="block w-full truncate rounded px-1 text-left text-xs text-accent hover:bg-hover">{row.title}</button>)}
        </section>;
      })}
    </div>
  </div>;
}
