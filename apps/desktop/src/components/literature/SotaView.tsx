import { useVirtualizer } from "@tanstack/react-virtual";
import { useCallback, useEffect, useRef, useState } from "react";
import type { CellValue } from "../../bindings/CellValue";
import type { SotaColumn } from "../../bindings/SotaColumn";
import type { SotaColumnType } from "../../bindings/SotaColumnType";
import type { SotaEdit } from "../../bindings/SotaEdit";
import type { SotaPage } from "../../bindings/SotaPage";
import { toIpcError } from "../../ipc/core";
import {
  sotaCreate,
  sotaEdit,
  sotaExport,
  sotaList,
  sotaPage,
} from "../../ipc/literature";
import { usePanes } from "../../stores/panes";
import { useAgentContext } from "../../stores/agentContext";
import { workbenchVisible } from "../../lib/workbenchVisibility";
import { notify } from "../../stores/toast";
import {
  Alert,
  button,
  input,
  toolbar,
  useLiteratureRevision,
  useRequest,
} from "./shared";

const PAGE = 100;
const HEIGHT = 34;
const COLUMN_TYPES: SotaColumnType[] = [
  "metric",
  "number",
  "text",
  "bool",
  "url",
  "complexity",
];
const blankColumn: SotaColumn = {
  key: "",
  label: "",
  type: "metric",
  unit: null,
  higherIsBetter: true,
};

export function cellText(value?: CellValue) {
  if (!value || value.type === "empty") return "—";
  return value.type === "bool"
    ? value.value
      ? "Yes"
      : "No"
    : String(value.value);
}

export default function SotaView({
  id,
  row,
  column,
}: {
  id?: string;
  row?: string;
  column?: string;
}) {
  return id ? (
    <Matrix
      key={JSON.stringify([id, row, column])}
      id={id}
      linkedRow={row}
      linkedColumn={column}
    />
  ) : (
    <MatrixList />
  );
}

function MatrixList() {
  const [revision] = useLiteratureRevision("sota");
  const get = useCallback(() => sotaList(), [revision]);
  const { value, error } = useRequest(get);
  const [name, setName] = useState("");
  const [id, setId] = useState("");
  const [description, setDescription] = useState("");
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  const open = usePanes((s) => s.showLiterature);
  const create = async () => {
    setBusy(true);
    setFailure("");
    try {
      const slug =
        id.trim() ||
        name
          .trim()
          .toLowerCase()
          .replace(/[^a-z0-9]+/g, "-")
          .replace(/^-|-$/g, "");
      const saved = await sotaCreate(
        slug,
        name.trim(),
        description.trim() || null,
      );
      open({ type: "sota", id: saved.id });
    } catch (err) {
      setFailure(toIpcError(err).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <form
        className={toolbar}
        onSubmit={(e) => {
          e.preventDefault();
          void create();
        }}
      >
        <input
          className={input}
          aria-label="Matrix title"
          placeholder="Matrix title"
          required
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
        <input
          className={input}
          aria-label="Matrix ID"
          placeholder="ID (optional)"
          value={id}
          onChange={(e) => setId(e.target.value)}
        />
        <input
          className={`${input} flex-1`}
          aria-label="Matrix description"
          placeholder="Description"
          value={description}
          onChange={(e) => setDescription(e.target.value)}
        />
        <button className={button} disabled={busy || !name.trim()}>
          Create matrix
        </button>
      </form>
      <Alert message={error || failure} />
      <ul className="min-h-0 flex-1 overflow-auto" aria-label="Matrices">
        {value?.length === 0 && (
          <li className="p-3 text-sm text-dim">
            Create a matrix to compare paper results.
          </li>
        )}
        {value?.map((m) => (
          <li key={m.id} className="border-b border-line">
            <button
              className="flex w-full items-center justify-between gap-3 px-3 py-2 text-left hover:bg-hover"
              onClick={() => open({ type: "sota", id: m.id })}
            >
              <span>
                {m.name}
                <span className="ml-2 font-mono text-xs text-dim">{m.id}</span>
              </span>
              <span className="font-mono text-xs text-dim">
                {m.rowCount} rows
              </span>
            </button>
          </li>
        ))}
      </ul>
    </>
  );
}

function Matrix({
  id,
  linkedRow,
  linkedColumn,
}: {
  id: string;
  linkedRow?: string;
  linkedColumn?: string;
}) {
  const [revision, refresh] = useLiteratureRevision("sota", id);
  const [offset, setOffset] = useState(0);
  const [sort, setSort] = useState<{ key: string; descending: boolean } | null>(
    null,
  );
  const [column, setColumn] = useState<SotaColumn>();
  const [draft, setDraft] = useState<{
    paper: string;
    column: SotaColumn;
    value: CellValue | undefined;
  }>();
  const [paper, setPaper] = useState("");
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const [output, setOutput] = useState("");
  const [deletion, setDeletion] = useState<SotaEdit>();
  const open = usePanes((s) => s.showLiterature);
  const get = useCallback(
    () =>
      sotaPage(
        id,
        offset,
        PAGE,
        sort?.key ?? null,
        sort?.descending ?? null,
        linkedRow ?? null,
      ),
    [id, offset, sort, linkedRow, revision],
  );
  const { value, error } = useRequest(get);
  const scroll = useRef<HTMLDivElement>(null);
  const rows = useVirtualizer({
    count: value?.rows.length ?? 0,
    getScrollElement: () => scroll.current,
    estimateSize: () => HEIGHT,
    overscan: 10,
    scrollMargin: HEIGHT,
  });
  const edit = async (change: SotaEdit) => {
    if (!value || busy) return;
    setBusy(true);
    setFailure("");
    try {
      await sotaEdit(id, value.revision, change);
      if (
        change.type === "removeColumn" ||
        (change.type === "column" && change.previous !== change.column.key)
      )
        setSort(null);
      if (change.type === "addRow") setPaper("");
      setColumn(undefined);
      setDraft(undefined);
      setDeletion(undefined);
      setOutput("");
      if (change.type === "removeRow" && value.rows.length === 1 && offset)
        setOffset(Math.max(0, offset - PAGE));
      refresh();
    } catch (err) {
      setFailure(toIpcError(err).message);
      refresh();
    } finally {
      setBusy(false);
    }
  };
  const page = (next: number) => {
    setOffset(next);
    scroll.current?.scrollTo(0, 0);
  };
  const sortBy = (c: SotaColumn) => {
    setSort((old) => ({
      key: c.key,
      descending:
        old?.key === c.key
          ? !old.descending
          : c.type === "metric" && c.higherIsBetter !== false,
    }));
    page(0);
  };
  const copy = async (text: string, message: string) => {
    try {
      await navigator.clipboard.writeText(text);
      notify(message);
    } catch (err) {
      setFailure(toIpcError(err).message);
    }
  };
  const grid = {
    gridTemplateColumns:
      `minmax(9rem, 1.1fr) repeat(${value?.columns.length ?? 0}, minmax(8rem, 1fr)) 3.5rem`.replace(
        "repeat(0, minmax(8rem, 1fr)) ",
        "",
      ),
  };
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className={toolbar}>
        <button className={button} onClick={() => open({ type: "sota" })}>
          All matrices
        </button>
        {value && <h2 className="font-semibold">{value.name}</h2>}
        {linkedRow && (
          <button className={button} onClick={() => open({ type: "sota", id })}>
            Show all rows
          </button>
        )}
        <div className="ml-auto flex flex-wrap gap-2">
          {workbenchVisible.agent && <button
            className={button}
            disabled={!value}
            onClick={() => useAgentContext.getState().pin({ target: { type: "sota", matrix: id }, label: value?.name ?? id, estTokens: 0 })}
          >
            Pin to agent
          </button>}
          <button
            className={button}
            onClick={() => void copy(`![[sota:${id}]]`, "Matrix embed copied")}
          >
            Copy embed
          </button>
          <button
            className={button}
            disabled={!value}
            onClick={() => {
              setFailure("");
              void sotaExport(id).then(setOutput, (err: unknown) =>
                setFailure(toIpcError(err).message),
              );
            }}
          >
            Export LaTeX
          </button>
        </div>
      </header>
      {value?.description && (
        <p className="selectable px-3 py-2 text-sm text-dim">
          {value.description}
        </p>
      )}
      <div className={toolbar}>
        <button
          className={button}
          disabled={!value || busy}
          onClick={() => {
            setDraft(undefined);
            setColumn(blankColumn);
          }}
        >
          Add column
        </button>
        <form
          className="flex gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            void edit({
              type: "addRow",
              paper: paper.trim().replace(/^@/, ""),
            });
          }}
        >
          <input
            className={input}
            aria-label="Row paper cite key"
            placeholder="@citekey"
            value={paper}
            onChange={(e) => setPaper(e.target.value)}
          />
          <button className={button} disabled={!value || busy || !paper.trim()}>
            Add row
          </button>
        </form>
      </div>
      <Alert
        message={
          error ||
          failure ||
          (linkedRow && value?.total === 0
            ? "The linked matrix row was removed."
            : "")
        }
      />
      {column && (
        <ColumnForm
          key={column.key}
          original={column}
          busy={busy}
          save={(next) =>
            void edit({
              type: "column",
              previous: column.key || null,
              column: next,
            })
          }
          cancel={() => setColumn(undefined)}
          remove={
            column.key
              ? () => setDeletion({ type: "removeColumn", column: column.key })
              : undefined
          }
        />
      )}
      {draft && (
        <CellForm
          key={`${draft.paper}:${draft.column.key}:${value?.revision}`}
          column={draft.column}
          value={draft.value}
          paper={draft.paper}
          busy={busy}
          save={(value) =>
            void edit({
              type: "cell",
              paper: draft.paper,
              column: draft.column.key,
              value,
            })
          }
          copy={() =>
            void copy(
              `[[sota:${id}#${draft.paper}.${draft.column.key}]]`,
              "Cell link copied",
            )
          }
          cancel={() => setDraft(undefined)}
        />
      )}
      {deletion && (
        <div role="alert" className={toolbar}>
          <span>
            Remove this{" "}
            {deletion.type === "removeColumn"
              ? "column and its cell values"
              : "row"}
            ?
          </span>
          <button
            className={button}
            disabled={busy}
            onClick={() => void edit(deletion)}
          >
            Confirm removal
          </button>
          <button className={button} onClick={() => setDeletion(undefined)}>
            Cancel
          </button>
        </div>
      )}
      <div
        ref={scroll}
        className="min-h-0 flex-1 overflow-auto"
        role="table"
        aria-label="SOTA results"
        aria-rowcount={(value?.total ?? 0) + 1}
      >
        <div className="w-max min-w-full">
          {value && (
            <div
              role="row"
              className="sticky top-0 z-10 grid h-[34px] border-b border-line bg-raised text-xs text-dim"
              style={grid}
            >
              <div role="columnheader" className="px-3 py-2">
                Paper
              </div>
              {value.columns.map((c) => (
                <div
                  role="columnheader"
                  key={c.key}
                  aria-sort={
                    sort?.key === c.key
                      ? sort.descending
                        ? "descending"
                        : "ascending"
                      : "none"
                  }
                  className="flex min-w-0 items-center border-l border-line px-2"
                >
                  <button
                    className="flex-1 truncate text-left hover:text-fg"
                    title={c.label}
                    onClick={() => sortBy(c)}
                  >
                    {c.label}
                    {c.unit ? ` (${c.unit})` : ""}
                    {sort?.key === c.key && (sort.descending ? " ↓" : " ↑")}
                  </button>
                  <button
                    className="px-1 text-dim hover:text-accent"
                    aria-label={`Edit column ${c.label}`}
                    onClick={() => {
                      setDraft(undefined);
                      setColumn(c);
                    }}
                  >
                    ⋯
                  </button>
                </div>
              ))}
              <div role="columnheader" aria-label="Row actions" />
            </div>
          )}
          {value?.rows.length === 0 && (
            <p className="p-3 text-sm text-dim">
              Add a paper to compare its results.
            </p>
          )}
          <div className="relative" style={{ height: rows.getTotalSize() }}>
            {rows.getVirtualItems().map((virtual) => {
              const row = value?.rows[virtual.index];
              if (!row || !value) return null;
              return (
                <div
                  key={row.paper}
                  role="row"
                  aria-rowindex={offset + virtual.index + 2}
                  className="absolute inset-x-0 grid border-b border-line hover:bg-hover"
                  style={{
                    ...grid,
                    height: virtual.size,
                    transform: `translateY(${virtual.start - HEIGHT}px)`,
                  }}
                >
                  <div role="cell" className="min-w-0 px-3 py-1.5">
                    <button
                      className="max-w-full truncate font-mono text-xs text-accent"
                      onClick={() => open({ type: "paper", key: row.paper })}
                    >
                      @{row.paper}
                    </button>
                  </div>
                  {value.columns.map((c) => (
                    <div
                      role="cell"
                      key={c.key}
                      className={`min-w-0 border-l border-line ${linkedRow === row.paper && linkedColumn === c.key ? "bg-accent-dim" : ""}`}
                    >
                      <button
                        className={`w-full truncate px-2 py-1.5 text-left font-mono text-xs tabular-nums ${value.best[c.key] === row.paper ? "font-semibold text-ok" : "text-fg"}`}
                        aria-label={`${row.paper}, ${c.label}, ${cellText(row.cells[c.key])}`}
                        title={cellText(row.cells[c.key])}
                        onClick={() => {
                          setColumn(undefined);
                          setDraft({
                            paper: row.paper,
                            column: c,
                            value: row.cells[c.key],
                          });
                        }}
                      >
                        {cellText(row.cells[c.key])}
                        {value.best[c.key] === row.paper && (
                          <span title="Best value"> ◇</span>
                        )}
                      </button>
                    </div>
                  ))}
                  <div role="cell" className="grid place-items-center">
                    <button
                      className="px-2 text-dim hover:text-err"
                      aria-label={`Remove row ${row.paper}`}
                      onClick={() =>
                        setDeletion({ type: "removeRow", paper: row.paper })
                      }
                    >
                      ×
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      </div>
      {value && <MatrixPager value={value} offset={offset} page={page} />}
      {output && (
        <div className="grid gap-2 border-t border-line p-2">
          <textarea
            readOnly
            rows={5}
            className={`${input} select-text font-mono text-xs`}
            aria-label="LaTeX matrix export"
            value={output}
            onFocus={(e) => e.target.select()}
          />
          <div className="flex gap-2">
            <button
              className={button}
              onClick={() => void copy(output, "LaTeX copied")}
            >
              Copy LaTeX
            </button>
            <button className={button} onClick={() => saveTex(id, output)}>
              Download .tex
            </button>
            <button className={button} onClick={() => setOutput("")}>
              Close
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

function saveTex(id: string, output: string) {
  const url = URL.createObjectURL(new Blob([output], { type: "text/plain" }));
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = `${id}.tex`;
  anchor.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1_000);
}

function MatrixPager({
  value,
  offset,
  page,
}: {
  value: SotaPage;
  offset: number;
  page: (offset: number) => void;
}) {
  return (
    <div className="flex items-center gap-2 border-t border-line px-3 py-2 text-xs text-dim">
      <button
        className={button}
        disabled={offset === 0}
        onClick={() => page(offset - PAGE)}
      >
        Previous
      </button>
      <span>
        {value.total ? offset + 1 : 0}–{Math.min(value.total, offset + PAGE)} of{" "}
        {value.total} rows
      </span>
      <button
        className={button}
        disabled={offset + PAGE >= value.total}
        onClick={() => page(offset + PAGE)}
      >
        Next
      </button>
    </div>
  );
}

function ColumnForm({
  original,
  busy,
  save,
  cancel,
  remove,
}: {
  original: SotaColumn;
  busy: boolean;
  save: (column: SotaColumn) => void;
  cancel: () => void;
  remove?: () => void;
}) {
  const [column, setColumn] = useState(original);
  return (
    <form
      className={`${toolbar} bg-raised`}
      onSubmit={(e) => {
        e.preventDefault();
        save({ ...column, key: column.key.trim(), label: column.label.trim() });
      }}
    >
      <input
        className={input}
        required
        aria-label="Column key"
        placeholder="Column key"
        value={column.key}
        onChange={(e) => setColumn({ ...column, key: e.target.value })}
      />
      <input
        className={input}
        required
        aria-label="Column label"
        placeholder="Label"
        value={column.label}
        onChange={(e) => setColumn({ ...column, label: e.target.value })}
      />
      <select
        className={input}
        aria-label="Column type"
        value={column.type}
        onChange={(e) =>
          setColumn({ ...column, type: e.target.value as SotaColumnType })
        }
      >
        {COLUMN_TYPES.map((type) => (
          <option key={type}>{type}</option>
        ))}
      </select>
      <input
        className={`${input} w-24`}
        aria-label="Column unit"
        placeholder="Unit"
        value={column.unit ?? ""}
        onChange={(e) => setColumn({ ...column, unit: e.target.value || null })}
      />
      {column.type === "metric" && (
        <label className="flex items-center gap-1 text-xs">
          <input
            type="checkbox"
            checked={column.higherIsBetter !== false}
            onChange={(e) =>
              setColumn({ ...column, higherIsBetter: e.target.checked })
            }
          />{" "}
          Higher is better
        </label>
      )}
      <button className={button} disabled={busy}>
        Save column
      </button>
      {remove && (
        <button type="button" className={button} onClick={remove}>
          Remove column
        </button>
      )}
      <button type="button" className={button} onClick={cancel}>
        Cancel
      </button>
    </form>
  );
}

function CellForm({
  column,
  value,
  paper,
  busy,
  save,
  copy,
  cancel,
}: {
  column: SotaColumn;
  value: CellValue | undefined;
  paper: string;
  busy: boolean;
  save: (value: CellValue) => void;
  copy: () => void;
  cancel: () => void;
}) {
  const [text, setText] = useState(
    value && value.type !== "empty" ? String(value.value) : "",
  );
  const [error, setError] = useState("");
  const number = column.type === "metric" || column.type === "number";
  useEffect(() => setError(""), [text]);
  return (
    <form
      className={`${toolbar} bg-raised`}
      onSubmit={(e) => {
        e.preventDefault();
        if (!text.trim()) {
          save({ type: "empty" });
          return;
        }
        if (number && !Number.isFinite(Number(text))) {
          setError("Enter a finite number.");
          return;
        }
        const value: CellValue = number
          ? { type: "number", value: Number(text) }
          : column.type === "bool"
            ? { type: "bool", value: text === "true" }
            : { type: column.type === "url" ? "url" : "text", value: text };
        save(value);
      }}
    >
      <label className="font-mono text-xs text-dim" htmlFor="sota-cell-value">
        @{paper} / {column.label}
      </label>
      {column.type === "bool" ? (
        <select
          id="sota-cell-value"
          className={input}
          value={text}
          onChange={(e) => setText(e.target.value)}
        >
          <option value="">Empty</option>
          <option value="true">Yes</option>
          <option value="false">No</option>
        </select>
      ) : (
        <input
          autoFocus
          id="sota-cell-value"
          className={`${input} flex-1`}
          type={column.type === "url" ? "url" : "text"}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
      )}
      <button className={button} disabled={busy}>
        Save cell
      </button>
      <button type="button" className={button} onClick={copy}>
        Copy cell link
      </button>
      <button type="button" className={button} onClick={cancel}>
        Cancel
      </button>
      <Alert message={error} />
    </form>
  );
}
