import { python } from "@codemirror/lang-python";
import { markdown as cmMarkdown } from "@codemirror/lang-markdown";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { Annotation, EditorState, type Extension } from "@codemirror/state";
import { drawSelection, EditorView, keymap } from "@codemirror/view";
import {
  useCallback,
  useEffect,
  useReducer,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import type { KernelInfo } from "../../bindings/KernelInfo";
import type { KernelState } from "../../bindings/KernelState";
import type { NbCellType } from "../../bindings/NbCellType";
import type { PythonEnv } from "../../bindings/PythonEnv";
import { toIpcError } from "../../ipc/core";
import {
  kernelExecute,
  kernelInterrupt,
  kernelRestart,
  kernelShutdown,
  kernelStart,
  kernelStatus,
  notebookOpen,
  notebookSave,
  pythonEnvs,
} from "../../ipc/notebooks";
import { nlmBinding, nlmPreferences } from "../../ipc/notebooklm";
import { loadKatex, renderMath } from "../../editor/katex";
import {
  ansiToSpans,
  classifyOutput,
  stripAnsi,
  type OutputView,
} from "../../lib/notebook/outputs";
import {
  INITIAL_MODEL,
  notebookReducer,
  type CellState,
  type NotebookAction,
} from "../../lib/notebook/model";
import { Markdown } from "../agent/Markdown";
import { useAssistant } from "../../stores/assistant";
import { useUi } from "../../stores/ui";
import { reportError } from "../../stores/toast";

// ─── Shared styles ────────────────────────────────────────────────────────────

const btn =
  "rounded border border-line-strong px-2 py-0.5 text-xs text-dim hover:bg-hover hover:text-fg disabled:opacity-40";
const iconBtn =
  "grid size-6 shrink-0 place-items-center rounded text-faint hover:bg-hover hover:text-fg disabled:opacity-30 text-xs";
const primary =
  "rounded bg-accent px-2.5 py-0.5 text-xs font-medium text-accent-fg hover:opacity-90 disabled:opacity-50";

// ─── CodeMirror cell editor ───────────────────────────────────────────────────

/** Marks external dispatch so the updateListener doesn't bounce. */
const ExternalDoc = Annotation.define<boolean>();

/** A minimal CodeMirror 6 editor used inside each cell. */
function CellCodeEditor({
  value,
  language,
  autoFocus,
  onChange,
  onShiftEnter,
  onCtrlEnter,
  onEscape,
}: {
  value: string;
  language: "python" | "markdown" | "raw";
  autoFocus?: boolean;
  onChange: (v: string) => void;
  onShiftEnter?: () => void;
  onCtrlEnter?: () => void;
  onEscape?: () => void;
}) {
  const containerRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const cbRef = useRef({ onChange, onShiftEnter, onCtrlEnter, onEscape });
  cbRef.current = { onChange, onShiftEnter, onCtrlEnter, onEscape };

  // Create / recreate when language changes.
  useEffect(() => {
    const parent = containerRef.current;
    if (!parent) return;

    const langExt: Extension =
      language === "python" ? python() : language === "markdown" ? cmMarkdown() : [];

    const view = new EditorView({
      state: EditorState.create({
        doc: value,
        extensions: [
          history(),
          drawSelection(),
          langExt,
          keymap.of([
            {
              key: "Shift-Enter",
              run: () => {
                cbRef.current.onShiftEnter?.();
                return true;
              },
            },
            {
              key: "Mod-Enter",
              run: () => {
                cbRef.current.onCtrlEnter?.();
                return true;
              },
            },
            {
              key: "Escape",
              run: () => {
                cbRef.current.onEscape?.();
                return true;
              },
            },
            ...historyKeymap,
            ...defaultKeymap,
          ]),
          EditorView.updateListener.of((update) => {
            if (
              update.docChanged &&
              !update.transactions.some((tr) => tr.annotation(ExternalDoc))
            ) {
              cbRef.current.onChange(update.state.doc.toString());
            }
          }),
          EditorView.theme({
            "&": { color: "var(--color-fg)", fontSize: "13px", fontFamily: "var(--font-mono)" },
            "&.cm-focused": { outline: "none" },
            ".cm-scroller": { fontFamily: "var(--font-mono)", lineHeight: "1.6", overflow: "visible" },
            ".cm-content": { padding: "6px 0", caretColor: "var(--color-accent)", userSelect: "text", minHeight: "1.6em" },
            ".cm-line": { padding: "0" },
            ".cm-cursor": { borderLeftColor: "var(--color-accent)", borderLeftWidth: "2px" },
            ".cm-selectionBackground, &.cm-focused .cm-selectionBackground": { backgroundColor: "var(--color-accent-dim)" },
            ".cm-activeLine": { backgroundColor: "transparent" },
          }),
        ],
      }),
      parent,
    });
    viewRef.current = view;
    if (autoFocus) view.focus();
    return () => {
      view.destroy();
      viewRef.current = null;
    };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [language]);

  // Sync external value changes (e.g. after doc reload).
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const current = view.state.doc.toString();
    if (current !== value) {
      view.dispatch({
        changes: { from: 0, to: current.length, insert: value },
        annotations: ExternalDoc.of(true),
      });
    }
  }, [value]);

  return <div ref={containerRef} className="w-full" />;
}

// ─── KaTeX output renderer ────────────────────────────────────────────────────

function LatexOutput({ source }: { source: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const [ready, setReady] = useState(false);
  useEffect(() => {
    let live = true;
    void loadKatex().then(() => live && setReady(true));
    return () => { live = false; };
  }, []);
  useEffect(() => {
    if (ready && ref.current) renderMath(ref.current, source, true);
  }, [ready, source]);
  return <div ref={ref} className="overflow-x-auto py-1">{ready ? null : <code className="font-mono text-dim">{source}</code>}</div>;
}

// ─── ANSI text renderer ───────────────────────────────────────────────────────

function AnsiText({ text, className }: { text: string; className?: string }) {
  const spans = ansiToSpans(text);
  return (
    <pre className={`selectable overflow-x-auto font-mono text-xs leading-relaxed ${className ?? ""}`}>
      {spans.map((s, i) => (
        s.cls ? <span key={i} className={s.cls}>{s.text}</span> : s.text
      ))}
    </pre>
  );
}

// ─── Single output block ──────────────────────────────────────────────────────

function OutputBlock({
  output,
  onFixWithAgent,
}: {
  output: Record<string, unknown>;
  onFixWithAgent?: () => void;
}) {
  const view = classifyOutput(output) as OutputView;

  switch (view.kind) {
    case "img":
      return (
        <img
          src={`data:${view.mimeType};base64,${view.data}`}
          alt=""
          className="max-w-full"
        />
      );
    case "svg":
      return <img src={view.src} alt="" className="max-w-full" />;
    case "html":
      return (
        <div
          className="selectable overflow-x-auto text-sm"
          // eslint-disable-next-line react/no-danger
          dangerouslySetInnerHTML={{ __html: view.html }}
        />
      );
    case "latex":
      return <LatexOutput source={view.source} />;
    case "markdown":
      return <Markdown text={view.text} />;
    case "text":
      return <AnsiText text={view.text} />;
    case "stream":
      return (
        <AnsiText
          text={view.text}
          className={view.name === "stderr" ? "text-err/90" : undefined}
        />
      );
    case "error":
      return (
        <div className="rounded border border-err/40 bg-err/5 p-2 text-xs">
          <p className="font-semibold text-err">
            {view.ename}: <span className="font-normal">{view.evalue}</span>
          </p>
          <AnsiText text={view.traceback.join("\n")} className="mt-1" />
          {onFixWithAgent && (
            <button
              type="button"
              className="mt-2 rounded border border-accent/50 px-2 py-0.5 text-xs text-accent hover:bg-accent/10"
              onClick={onFixWithAgent}
            >
              Fix Cell with Agent
            </button>
          )}
        </div>
      );
    case "unknown":
      return null;
  }
}

// ─── Cell component ───────────────────────────────────────────────────────────

type RunCell = (id: string) => Promise<void>;

function buildAgentDraft(
  nbPath: string,
  failingCell: CellState,
  cells: CellState[],
  traceback: string[],
): string {
  const idx = cells.findIndex((c) => c.id === failingCell.id);
  const preceding = cells
    .slice(0, idx)
    .filter((c) => c.cellType === "code")
    .slice(-3)
    .map((c) => `\`\`\`python\n${c.source}\n\`\`\``)
    .join("\n\n");

  const tb = traceback.map((line) => stripAnsi(line)).join("\n");

  return [
    `Notebook: ${nbPath}`,
    preceding && `Context (preceding cells):\n${preceding}`,
    `Failing cell:\n\`\`\`python\n${failingCell.source}\n\`\`\``,
    `Traceback:\n${tb}`,
    `Fix this cell in place in ${nbPath}.`,
  ]
    .filter(Boolean)
    .join("\n\n");
}

function CellItem({
  cell,
  nbPath,
  allCells,
  isActive,
  onActivate,
  dispatch,
  runCell,
  kernelBusy,
}: {
  cell: CellState;
  nbPath: string;
  allCells: CellState[];
  isActive: boolean;
  onActivate: () => void;
  dispatch: (a: NotebookAction) => void;
  runCell: RunCell;
  kernelBusy: boolean;
}) {
  const [editing, setEditing] = useState(false);
  const isCode = cell.cellType === "code";
  const isMd = cell.cellType === "markdown";

  const handleFixWithAgent = useCallback(
    (traceback: string[]) => {
      const draft = buildAgentDraft(nbPath, cell, allCells, traceback);
      useUi.getState().setAssistantOpen(true);
      useAssistant.getState().setMode("editor");
      useAssistant.getState().setTab("chat");
      useAssistant.getState().setDraft(draft);
    },
    [nbPath, cell, allCells],
  );

  const startEditing = () => {
    setEditing(true);
    onActivate();
  };
  const stopEditing = () => setEditing(false);

  const handleShiftEnter = () => {
    if (isCode) {
      void runCell(cell.id);
    } else {
      setEditing(false);
    }
  };

  const handleCtrlEnter = () => {
    if (isCode) {
      void runCell(cell.id);
      // Stay on same cell (do not move focus)
    }
  };

  const counter =
    isCode
      ? cell.executionCount != null
        ? `[${cell.executionCount}]`
        : "[ ]"
      : "";

  return (
    <div
      className={`group/cell relative flex gap-2 border-b border-line px-3 py-2 ${isActive ? "bg-raised" : "hover:bg-raised/50"}`}
      onClick={onActivate}
      onKeyDown={(e: KeyboardEvent) => { if (e.key === "Enter" && !isCode && !editing) { e.preventDefault(); startEditing(); } }}
      tabIndex={0}
      aria-label={`${cell.cellType} cell`}
    >
      {/* Gutter */}
      <div className="mt-1 w-10 shrink-0 text-right font-mono text-2xs text-faint tabular-nums select-none">
        {counter}
      </div>

      {/* Cell body */}
      <div className="min-w-0 flex-1">
        {/* Per-cell toolbar */}
        <div className="mb-1 flex items-center gap-1 opacity-0 transition-opacity group-hover/cell:opacity-100 focus-within:opacity-100">
          {isCode && (
            <button
              type="button"
              title="Run cell (Shift+Enter)"
              aria-label="Run cell"
              className={iconBtn}
              disabled={kernelBusy}
              onClick={(e) => { e.stopPropagation(); void runCell(cell.id); }}
            >
              ▶
            </button>
          )}
          <button
            type="button"
            title="Move up"
            aria-label="Move cell up"
            className={iconBtn}
            onClick={(e) => { e.stopPropagation(); dispatch({ type: "moveUp", id: cell.id }); }}
          >
            ↑
          </button>
          <button
            type="button"
            title="Move down"
            aria-label="Move cell down"
            className={iconBtn}
            onClick={(e) => { e.stopPropagation(); dispatch({ type: "moveDown", id: cell.id }); }}
          >
            ↓
          </button>
          <button
            type="button"
            title="Insert code cell below"
            aria-label="Insert code cell below"
            className={iconBtn}
            onClick={(e) => { e.stopPropagation(); dispatch({ type: "insertBelow", id: cell.id, cellType: "code" }); }}
          >
            +
          </button>
          <select
            aria-label="Cell type"
            value={cell.cellType}
            className="rounded border border-line-strong bg-bg px-1 py-px text-2xs text-dim focus:border-accent"
            onChange={(e) => {
              e.stopPropagation();
              dispatch({ type: "changeType", id: cell.id, cellType: e.target.value as NbCellType });
            }}
            onClick={(e) => e.stopPropagation()}
          >
            <option value="code">Code</option>
            <option value="markdown">Markdown</option>
            <option value="raw">Raw</option>
          </select>
          <button
            type="button"
            title="Delete cell"
            aria-label="Delete cell"
            className={`${iconBtn} ml-auto text-err hover:text-err`}
            onClick={(e) => { e.stopPropagation(); dispatch({ type: "deleteCell", id: cell.id }); }}
          >
            ✕
          </button>
        </div>

        {/* Editor or rendered content */}
        {isCode ? (
          <CellCodeEditor
            value={cell.source}
            language="python"
            autoFocus={isActive}
            onChange={(v) => dispatch({ type: "editSource", id: cell.id, source: v })}
            onShiftEnter={handleShiftEnter}
            onCtrlEnter={handleCtrlEnter}
          />
        ) : isMd ? (
          editing ? (
            <CellCodeEditor
              value={cell.source}
              language="markdown"
              autoFocus
              onChange={(v) => dispatch({ type: "editSource", id: cell.id, source: v })}
              onShiftEnter={stopEditing}
              onEscape={stopEditing}
            />
          ) : (
            <div
              className="cursor-text"
              onDoubleClick={(e) => { e.stopPropagation(); startEditing(); }}
              title="Double-click or Enter to edit"
            >
              {cell.source ? (
                <Markdown text={cell.source} />
              ) : (
                <p className="text-sm text-faint italic">Empty markdown cell — double-click to edit</p>
              )}
            </div>
          )
        ) : (
          <CellCodeEditor
            value={cell.source}
            language="raw"
            onChange={(v) => dispatch({ type: "editSource", id: cell.id, source: v })}
            onShiftEnter={stopEditing}
            onEscape={stopEditing}
          />
        )}

        {/* Outputs */}
        {cell.outputs.length > 0 && (
          <div className="mt-2 space-y-1 border-t border-line/50 pt-2">
            {cell.outputs.map((output, i) => {
              const rawErr = output as Record<string, unknown>;
              const isErr = rawErr["output_type"] === "error";
              const tb = isErr && Array.isArray(rawErr["traceback"])
                ? (rawErr["traceback"] as unknown[]).map(String)
                : [];
              return (
                <OutputBlock
                  key={i}
                  output={rawErr}
                  onFixWithAgent={isErr ? () => handleFixWithAgent(tb) : undefined}
                />
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}

// ─── Kernel state badge ───────────────────────────────────────────────────────

const STATE_COLOR: Record<string, string> = {
  starting: "text-warn",
  idle: "text-ok",
  busy: "text-accent",
  dead: "text-err",
};

function KernelBadge({ state, info }: { state: KernelState | null; info: KernelInfo | null }) {
  if (!state && !info) return <span className="text-2xs text-faint">no kernel</span>;
  const cls = state ? (STATE_COLOR[state] ?? "text-dim") : "text-faint";
  const backend = info ? ` · ${info.backend}` : "";
  return (
    <span className={`font-mono text-2xs tabular-nums ${cls}`}>
      {state ?? "—"}{backend}
    </span>
  );
}

// ─── Main NotebookView ────────────────────────────────────────────────────────

/** Full-pane executable Jupyter notebook viewer. Props: workspace-relative path. */
export default function NotebookView({ path }: { path: string }) {
  const [model, dispatch] = useReducer(notebookReducer, INITIAL_MODEL);
  const modelRef = useRef(model);
  modelRef.current = model;

  const [loadError, setLoadError] = useState<string | null>(null);
  const [kernelState, setKernelState] = useState<KernelState | null>(null);
  const [kernelInfo, setKernelInfo] = useState<KernelInfo | null>(null);
  const kernelStateRef = useRef(kernelState);
  kernelStateRef.current = kernelState;

  const [envs, setEnvs] = useState<PythonEnv[]>([]);
  const [selectedEnvId, setSelectedEnvId] = useState<string | null>(null);
  const selectedEnvIdRef = useRef(selectedEnvId);
  selectedEnvIdRef.current = selectedEnvId;
  const bindingRef = useRef<{ preferredAgent: string; preferredPythonEnv: string | null } | null>(null);

  const [activeCellId, setActiveCellId] = useState<string | null>(null);
  const [conflictBanner, setConflictBanner] = useState(false);
  const [saveStatus, setSaveStatus] = useState<"saved" | "saving" | "unsaved">("saved");
  const saveTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  // ── Load notebook ──────────────────────────────────────────────────────────
  useEffect(() => {
    let live = true;
    setLoadError(null);
    setSaveStatus("saved");
    setKernelState(null);
    setKernelInfo(null);
    setActiveCellId(null);
    setConflictBanner(false);

    void (async () => {
      try {
        const [doc, envList, binding, kStatus] = await Promise.all([
          notebookOpen(path),
          pythonEnvs(),
          nlmBinding().catch(() => null),
          kernelStatus(path).catch(() => null),
        ]);
        if (!live) return;
        dispatch({ type: "load", cells: doc.cells, mtime: doc.mtime });
        setEnvs(envList);
        bindingRef.current = binding;

        // Pick default env
        const preferred = binding?.preferredPythonEnv ?? null;
        const defaultEnv =
          envList.find((e) => e.id === preferred) ??
          envList.find((e) => e.hasIpykernel) ??
          envList[0] ??
          null;
        setSelectedEnvId(defaultEnv?.id ?? null);

        if (kStatus) {
          setKernelInfo(kStatus);
        }
      } catch (e) {
        if (!live) return;
        setLoadError(toIpcError(e).message);
      }
    })();

    return () => { live = false; };
  }, [path]);

  // ── Autosave ───────────────────────────────────────────────────────────────
  const save = useCallback(async (force = false) => {
    const m = modelRef.current;
    if (!m.dirty && !force) return;
    if (saveTimerRef.current) { clearTimeout(saveTimerRef.current); saveTimerRef.current = null; }
    setSaveStatus("saving");
    try {
      const newMtime = await notebookSave(path, m.cells, m.baseMtime);
      dispatch({ type: "saved", mtime: newMtime });
      setSaveStatus("saved");
    } catch (e) {
      const err = toIpcError(e);
      if (err.code === "conflict") {
        setConflictBanner(true);
      }
      setSaveStatus("unsaved");
      if (err.code !== "conflict") reportError(e);
    }
  }, [path]);

  useEffect(() => {
    if (!model.dirty) return;
    setSaveStatus("unsaved");
    if (saveTimerRef.current) clearTimeout(saveTimerRef.current);
    saveTimerRef.current = setTimeout(() => void save(), 800);
    return () => { if (saveTimerRef.current) clearTimeout(saveTimerRef.current); };
  }, [model.dirty, model.cells, save]);

  // ── Kernel controls ────────────────────────────────────────────────────────
  const handleKernelStart = useCallback(async () => {
    try {
      const info = await kernelStart(path, selectedEnvIdRef.current);
      setKernelInfo(info);
    } catch (e) { reportError(e); }
  }, [path]);

  const handleKernelRestart = useCallback(async () => {
    try {
      setKernelState("starting");
      const info = await kernelRestart(path);
      setKernelInfo(info);
    } catch (e) { reportError(e); }
  }, [path]);

  const handleKernelInterrupt = useCallback(async () => {
    try { await kernelInterrupt(path); } catch (e) { reportError(e); }
  }, [path]);

  const handleKernelShutdown = useCallback(async () => {
    try {
      await kernelShutdown(path);
      setKernelInfo(null);
      setKernelState(null);
    } catch (e) { reportError(e); }
  }, [path]);

  // ── Run a single cell ──────────────────────────────────────────────────────
  const runCell = useCallback<RunCell>(async (cellId) => {
    const cell = modelRef.current.cells.find((c) => c.id === cellId);
    if (!cell || cell.cellType !== "code") return;

    // Ensure kernel is running
    if (!kernelStateRef.current || kernelStateRef.current === "dead") {
      try {
        const info = await kernelStart(path, selectedEnvIdRef.current);
        setKernelInfo(info);
        setKernelState("idle");
      } catch (e) { reportError(e); return; }
    }

    // Clear outputs before execution
    dispatch({ type: "clearOutputs", id: cellId });
    setKernelState("busy");

    try {
      await kernelExecute(path, cellId, cell.source, (event) => {
        dispatch({ type: "applyEvent", event });
        if (event.type === "status") setKernelState(event.state);
        if (event.type === "exited") {
          setKernelState("dead");
        }
      });
    } catch (e) {
      setKernelState("idle");
      reportError(e);
    }

    // Move focus to next cell
    setActiveCellId((id) => {
      const cells = modelRef.current.cells;
      const idx = cells.findIndex((c) => c.id === id);
      return cells[idx + 1]?.id ?? id;
    });

    // Trigger autosave
    if (saveTimerRef.current) clearTimeout(saveTimerRef.current);
    saveTimerRef.current = setTimeout(() => void save(), 800);
  }, [path, save]);

  // ── Run all cells ──────────────────────────────────────────────────────────
  const runAll = useCallback(async () => {
    for (const cell of modelRef.current.cells) {
      if (cell.cellType === "code") await runCell(cell.id);
    }
  }, [runCell]);

  // ── Env change ─────────────────────────────────────────────────────────────
  const handleEnvChange = useCallback(async (envId: string) => {
    setSelectedEnvId(envId);
    const binding = bindingRef.current;
    if (binding) {
      try {
        // eslint-disable-next-line @typescript-eslint/no-explicit-any
        await nlmPreferences(binding.preferredAgent as any, envId);
        bindingRef.current = { ...binding, preferredPythonEnv: envId };
      } catch { /* non-critical */ }
    }
    if (kernelStateRef.current && kernelStateRef.current !== "dead") {
      void handleKernelRestart();
    }
  }, [handleKernelRestart]);

  if (loadError) {
    return (
      <div className="flex h-full items-center justify-center">
        <p className="text-sm text-err">{loadError}</p>
      </div>
    );
  }

  const kernelBusy = kernelState === "busy" || kernelState === "starting";

  return (
    <div className="flex h-full min-h-0 flex-col">
      {/* Toolbar */}
      <div className="flex shrink-0 flex-wrap items-center gap-1.5 border-b border-line px-3 py-1.5">
        {/* Env select */}
        <select
          aria-label="Python environment"
          value={selectedEnvId ?? ""}
          onChange={(e) => void handleEnvChange(e.target.value)}
          className="rounded border border-line-strong bg-bg px-1.5 py-0.5 text-xs text-fg focus:border-accent"
        >
          {envs.length === 0 && <option value="">No environments</option>}
          {envs.map((env) => (
            <option key={env.id} value={env.id}>
              {env.label}{env.hasIpykernel ? "" : " (no ipykernel: bridge)"}
            </option>
          ))}
        </select>

        {/* Kernel controls */}
        <button type="button" className={btn} onClick={() => void handleKernelStart()} disabled={kernelBusy}>
          Start
        </button>
        <button type="button" className={btn} onClick={() => void handleKernelRestart()} disabled={!kernelState || kernelState === "dead"}>
          Restart
        </button>
        <button type="button" className={btn} onClick={() => void handleKernelInterrupt()} disabled={kernelState !== "busy"}>
          Interrupt
        </button>
        <button type="button" className={btn} onClick={() => void handleKernelShutdown()} disabled={!kernelState || kernelState === "dead"}>
          Shutdown
        </button>

        {/* Kernel state badge */}
        <KernelBadge state={kernelState} info={kernelInfo} />

        <div className="ml-auto flex items-center gap-2">
          <button type="button" className={primary} onClick={() => void runAll()} disabled={kernelBusy}>
            Run all
          </button>
          <span
            className={`font-mono text-2xs tabular-nums ${
              saveStatus === "saved" ? "text-faint" : saveStatus === "saving" ? "text-warn" : "text-err"
            }`}
          >
            {saveStatus === "saved" ? "Saved" : saveStatus === "saving" ? "Saving…" : "Unsaved"}
          </span>
        </div>
      </div>

      {/* Conflict banner */}
      {conflictBanner && (
        <div
          role="alert"
          className="flex shrink-0 items-center gap-3 border-b border-warn/50 bg-warn/10 px-3 py-1.5 text-xs text-warn"
        >
          <span className="flex-1">The file was changed on disk. Reload to get the latest, or keep your edits.</span>
          <button
            type="button"
            className="rounded border border-warn/50 px-2 py-0.5 hover:bg-warn/10"
            onClick={() => {
              setConflictBanner(false);
              setLoadError(null);
              void notebookOpen(path).then((doc) => {
                dispatch({ type: "load", cells: doc.cells, mtime: doc.mtime });
                setSaveStatus("saved");
                setConflictBanner(false);
              }, reportError);
            }}
          >
            Reload
          </button>
          <button
            type="button"
            className="rounded border border-warn/50 px-2 py-0.5 hover:bg-warn/10"
            onClick={() => {
              setConflictBanner(false);
              dispatch({ type: "saved", mtime: 0 }); // zero baseMtime = force save
              void save(true);
            }}
          >
            Keep mine
          </button>
        </div>
      )}

      {/* Cell list */}
      <div className="min-h-0 flex-1 overflow-auto">
        {model.cells.length === 0 ? (
          <p className="p-4 text-sm text-faint">Empty notebook.</p>
        ) : (
          model.cells.map((cell) => (
            <CellItem
              key={cell.id}
              cell={cell}
              nbPath={path}
              allCells={model.cells}
              isActive={activeCellId === cell.id}
              onActivate={() => setActiveCellId(cell.id)}
              dispatch={dispatch}
              runCell={runCell}
              kernelBusy={kernelBusy}
            />
          ))
        )}
        {/* Insert cell at end */}
        <div className="flex gap-2 px-3 py-2">
          <button
            type="button"
            className={btn}
            onClick={() => {
              const last = model.cells[model.cells.length - 1];
              if (last) dispatch({ type: "insertBelow", id: last.id, cellType: "code" });
              else dispatch({ type: "insertBelow", id: "", cellType: "code" });
            }}
          >
            + Code
          </button>
          <button
            type="button"
            className={btn}
            onClick={() => {
              const last = model.cells[model.cells.length - 1];
              if (last) dispatch({ type: "insertBelow", id: last.id, cellType: "markdown" });
            }}
          >
            + Markdown
          </button>
        </div>
      </div>
    </div>
  );
}
