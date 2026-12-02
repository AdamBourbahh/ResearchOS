import { lazy, Suspense, useEffect, useMemo, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import type { AssistantMode } from "../../bindings/AssistantMode";
import type { AssistantTurn } from "../../bindings/AssistantTurn";
import type { NlmCitation } from "../../bindings/NlmCitation";
import type { StudioArtifact } from "../../bindings/StudioArtifact";
import type { StudioKind } from "../../bindings/StudioKind";
import { assistantLocate } from "../../ipc/assistant";
import { nlmStudioCreate, nlmStudioDownload, nlmStudioStatus } from "../../ipc/notebooklm";
import { noteIdOf } from "../../lib/files/path";
import { SYNC_DOT, SYNC_LABEL } from "../../lib/notebooklm";
import { useAgentContext } from "../../stores/agentContext";
import { useAssistant } from "../../stores/assistant";
import { useCli } from "../../stores/cli";
import { useFiles } from "../../stores/files";
import { useNotebookLm } from "../../stores/notebooklm";
import { usePanes } from "../../stores/panes";
import { notify, reportError } from "../../stores/toast";
import { useUi } from "../../stores/ui";
import { useWorkspace } from "../../stores/workspace";
import { LiveTurn } from "../agent/TurnView";
import { Markdown } from "../agent/Markdown";
import { Segmented } from "../Segmented";

const XTermView = lazy(() => import("../agent/XTermView"));

const MODES: { id: AssistantMode; label: string }[] = [
  { id: "notebookLm", label: "NotebookLM" },
  { id: "verifier", label: "Verifier" },
  { id: "editor", label: "Editor" },
];
const LABELS = MODES.map((m) => m.label);
const STUDIO: { kind: StudioKind; label: string }[] = [
  { kind: "report", label: "Study guide" },
  { kind: "flashcards", label: "Flashcards" },
  { kind: "quiz", label: "Quiz" },
  { kind: "mindMap", label: "Mind map" },
  { kind: "audio", label: "Audio overview" },
];
const KIND_OF_REMOTE: Record<string, StudioKind> = { report: "report", flashcards: "flashcards", quiz: "quiz", mind_map: "mindMap", audio: "audio" };

const btn = "rounded-md border border-line-strong bg-raised px-2 py-1 text-xs hover:bg-hover disabled:opacity-50";
const primary = "rounded-md bg-accent px-2.5 py-1 text-xs font-medium text-accent-fg hover:opacity-90 disabled:opacity-50";

/** Open the place a NotebookLM citation points to (file, heading line, PDF page, cell). */
async function openCitation(c: NlmCitation): Promise<void> {
  if (!c.path) {
    notify("This source was not uploaded from this workspace");
    return;
  }
  try {
    const t = await assistantLocate(c.path, c.citedText ?? "");
    const panes = usePanes.getState();
    if (/\.md$/i.test(t.path)) await panes.openNote(noteIdOf(t.path), t.line ?? undefined);
    else if (/\.pdf$/i.test(t.path)) panes.showFile(t.path, "pdf", t.page ?? undefined);
    else {
      panes.showFile(t.path, /\.ipynb$/i.test(t.path) ? "code" : "text");
      if (t.cell) notify(`Cited passage is in cell ${t.cell}`);
      else if (t.line) notify(`Cited passage is on line ${t.line}`);
    }
  } catch (e) {
    reportError(e);
  }
}

function Turn({ turn }: { turn: AssistantTurn }) {
  const user = turn.role === "user";
  return (
    <article aria-label={user ? "You" : "Assistant"} className={`flex flex-col gap-1 px-3 py-1.5 ${user ? "items-end" : "items-start"}`}>
      <div className={`max-w-full rounded-lg border px-2.5 py-1.5 text-sm ${user ? "border-accent/40 bg-accent-dim" : turn.failed ? "border-err/50 bg-raised" : "border-line bg-raised"}`}>
        {user ? <p className="selectable whitespace-pre-wrap break-words">{turn.text}</p> : <Markdown text={turn.text || "(no reply)"} />}
      </div>
      {turn.citations.length > 0 && (
        <div className="flex flex-wrap gap-1" aria-label="Citations">
          {turn.citations.map((c) => (
            <button key={c.number} type="button" title={c.citedText ?? c.path ?? c.sourceId} onClick={() => void openCitation(c)}
              className="rounded border border-line bg-surface px-1.5 py-px font-mono text-2xs text-dim hover:border-accent hover:text-fg">
              [{c.number}] {c.path ? c.path.split("/").pop() : "source"}
            </button>
          ))}
        </div>
      )}
    </article>
  );
}

function Composer({ placeholder, busy, onSend }: { placeholder: string; busy: boolean; onSend: (text: string) => Promise<boolean> }) {
  const storeDraft = useAssistant((s) => s.draft);
  const [text, setText] = useState("");

  // Apply store draft when it is set externally (e.g. "Fix Cell with Agent").
  useEffect(() => {
    if (storeDraft) setText(storeDraft);
  }, [storeDraft]);

  const submit = (e?: FormEvent) => {
    e?.preventDefault();
    if (!text.trim() || busy) return;
    void onSend(text).then((ok) => {
      if (ok) {
        setText("");
        useAssistant.getState().setDraft("");
      }
    });
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      submit();
    }
  };
  return (
    <form onSubmit={submit} className="flex shrink-0 gap-2 border-t border-line p-2">
      <textarea aria-label="Message" value={text} rows={3} placeholder={placeholder} onChange={(e) => setText(e.target.value)} onKeyDown={onKey}
        className="min-h-0 flex-1 resize-none rounded-md border border-line-strong bg-bg px-2 py-1.5 text-sm outline-none focus:border-accent" />
      <button type="submit" className={`${primary} self-end`} disabled={busy || !text.trim()}>Send</button>
    </form>
  );
}

function SourcesDrawer() {
  const statuses = useNotebookLm((s) => s.statuses);
  const syncing = useNotebookLm((s) => s.syncing);
  const selected = useAssistant((s) => s.selected);
  const [open, setOpen] = useState(false);
  const paths = useMemo(() => Object.keys(statuses).sort(), [statuses]);
  const stale = selected.filter((p) => statuses[p] && statuses[p] !== "synced");
  return (
    <section aria-label="Sources" className="shrink-0 border-b border-line">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs text-dim hover:text-fg">
        <span className="font-medium">Sources</span>
        <span className="font-mono text-2xs tabular-nums text-faint">{selected.length ? `${selected.length} selected` : "all synced sources"}</span>
        <span className="ml-auto">{open ? "▾" : "▸"}</span>
      </button>
      {open && (
        <div className="grid gap-1.5 px-3 pb-2">
          {paths.length === 0 && <p className="text-xs text-faint">No files here can become sources yet (PDF, Markdown, LaTeX, notebooks, text, CSV).</p>}
          <ul className="max-h-48 overflow-auto">
            {paths.map((p) => (
              <li key={p}>
                <label className="flex items-center gap-2 py-0.5 text-xs">
                  <input type="checkbox" checked={selected.includes(p)} onChange={() => useAssistant.getState().toggleSource(p)} />
                  <span className={`size-1.5 shrink-0 rounded-full ${SYNC_DOT[statuses[p]!]}`} title={SYNC_LABEL[statuses[p]!]} aria-label={SYNC_LABEL[statuses[p]!]} role="img" />
                  <span className="min-w-0 truncate font-mono">{p}</span>
                </label>
              </li>
            ))}
          </ul>
          <div className="flex flex-wrap gap-1.5">
            <button type="button" className={btn} disabled={!stale.length || syncing} onClick={() => void useNotebookLm.getState().sync(stale)}>
              {syncing ? "Syncing…" : `Sync Selected Files${stale.length ? ` (${stale.length})` : ""}`}
            </button>
            {selected.length > 0 && <button type="button" className={btn} onClick={() => useAssistant.getState().setSelected([])}>Clear selection</button>}
          </div>
          <p className="text-2xs text-faint">Checked synced files limit the answers; with none checked every source is used.</p>
        </div>
      )}
    </section>
  );
}

function StudioBar() {
  const [artifacts, setArtifacts] = useState<StudioArtifact[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const refresh = async () => {
    try {
      setArtifacts(await nlmStudioStatus());
    } catch (e) {
      reportError(e);
    }
  };
  const create = async (kind: StudioKind) => {
    setBusy(kind);
    try {
      const sourceIds = useAssistant.getState().selected
        .map((p) => useNotebookLm.getState().binding?.syncedSources[p]?.remoteSourceId)
        .filter((id): id is string => !!id);
      await nlmStudioCreate(kind, sourceIds);
      notify("Generation started; refresh to see when it is ready");
      await refresh();
    } catch (e) {
      reportError(e);
    } finally {
      setBusy(null);
    }
  };
  const download = async (a: StudioArtifact) => {
    const kind = KIND_OF_REMOTE[a.kind];
    if (!kind) return;
    setBusy(a.id);
    try {
      const rel = await nlmStudioDownload(kind, a.id);
      notify(`Saved to ${rel}`, { label: "Show in Files", run: () => { usePanes.getState().showPlanner("files"); void useFiles.getState().reveal(rel); } });
    } catch (e) {
      reportError(e);
    } finally {
      setBusy(null);
    }
  };
  return (
    <details className="shrink-0 border-b border-line px-3 py-1.5 text-xs" onToggle={(e) => (e.currentTarget.open ? void refresh() : undefined)}>
      <summary className="cursor-pointer text-dim hover:text-fg"><span className="font-medium">Studio</span> <span className="text-faint">· saved to artifacts/</span></summary>
      <div className="mt-1.5 flex flex-wrap gap-1.5">
        {STUDIO.map((s) => <button key={s.kind} type="button" className={btn} disabled={busy !== null} onClick={() => void create(s.kind)}>{busy === s.kind ? "Starting…" : s.label}</button>)}
        <button type="button" className={btn} onClick={() => void refresh()}>Refresh</button>
      </div>
      {artifacts.length > 0 && (
        <ul className="mt-1.5 grid gap-1">
          {artifacts.map((a) => (
            <li key={a.id} className="flex items-center gap-2">
              <span className="min-w-0 flex-1 truncate">{a.kind.replace("_", " ")}</span>
              <span className={`font-mono text-2xs ${a.status === "completed" ? "text-ok" : "text-faint"}`}>{a.status === "unknown" ? "generating" : a.status}</span>
              <button type="button" className={btn} disabled={a.status !== "completed" || busy !== null || !KIND_OF_REMOTE[a.kind]} onClick={() => void download(a)}>Download</button>
            </li>
          ))}
        </ul>
      )}
    </details>
  );
}

function NotebookMode() {
  const binding = useNotebookLm((s) => s.binding);
  const health = useNotebookLm((s) => s.health);
  const asking = useAssistant((s) => s.asking);
  if (health?.type === "notInstalled") {
    return <p className="p-3 text-sm text-dim">Install the <code>nlm</code> CLI (<code>uv tool install notebooklm-mcp-cli</code>) and run <code>nlm login</code> to use NotebookLM mode.</p>;
  }
  if (!binding?.notebookId) {
    return (
      <div className="grid gap-2 p-3 text-sm text-dim">
        <p>Link this workspace to a Gemini Notebook to ask grounded questions about its sources.</p>
        <div><button type="button" className={primary} onClick={() => usePanes.getState().showPlanner("settings")}>Link a notebook in Settings</button></div>
      </div>
    );
  }
  return (
    <>
      <SourcesDrawer />
      <StudioBar />
      <Thread mode="notebookLm" />
      <Composer placeholder={`Ask ${binding.notebookTitle || "the notebook"} (answers cite its sources)`} busy={asking} onSend={(t) => useAssistant.getState().askNotebook(t)} />
    </>
  );
}

function Thread({ mode }: { mode: AssistantMode }) {
  const turns = useAssistant((s) => s.turns);
  const live = useAssistant((s) => s.live);
  const asking = useAssistant((s) => s.asking);
  const end = useRef<HTMLDivElement>(null);
  const mine = useMemo(() => turns.filter((t) => t.mode === mode), [turns, mode]);
  useEffect(() => end.current?.scrollIntoView?.({ block: "end" }), [mine.length, live?.text]);
  return (
    <div className="min-h-0 flex-1 overflow-auto py-2" aria-live="polite">
      {mine.length === 0 && !live && <p className="px-3 text-sm text-faint">No messages in this mode yet.</p>}
      {mine.map((t, i) => <Turn key={`${t.at}-${i}`} turn={t} />)}
      {asking && mode === "notebookLm" && <p className="px-3 text-xs text-faint">Asking the notebook…</p>}
      {live && mode !== "notebookLm" && <div className="px-3"><LiveTurn turn={live} /></div>}
      <div ref={end} />
    </div>
  );
}

function AgentMode({ mode }: { mode: AssistantMode }) {
  const status = useAssistant((s) => s.status);
  const pid = useAssistant((s) => s.pid);
  const chips = useAgentContext((s) => s.chips);
  const binding = useNotebookLm((s) => s.binding);
  if (!status) return <p className="p-3 text-sm text-faint">Checking local agents…</p>;
  const agy = status.agent === "antigravity";
  const template = agy ? "agy" : mode === "verifier" ? "claude-verifier" : "claude-editor";
  const available = agy ? status.agyAvailable : status.claudeAvailable;
  if (!available) {
    return (
      <p className="p-3 text-sm text-dim">
        {agy ? <>Antigravity CLI (<code>agy</code>) was not found. Install it (for example <code>sudo snap install antigravity-cli</code>) or choose Claude Code in Settings › Gemini Notebook.</>
          : <>Claude Code (<code>claude</code>) was not found on PATH. Install it and sign in, or choose Antigravity in Settings.</>}
      </p>
    );
  }
  const trusted = status.trusted.includes(template);
  return (
    <>
      <div className="shrink-0 border-b border-line px-3 py-1.5 text-xs text-dim">
        {mode === "verifier" ? "Read-only cross-check: [Source] vs [External Verification]." : "May create and edit files in this workspace. Open notes with unsaved edits are never overwritten."}
        {binding?.notebookId && status.notebooklmMcpAvailable && <span className="ml-1 text-faint">Gemini Notebook tools attached.</span>}
        {agy && <span className="ml-1 text-faint">Antigravity runs in the Terminal tab.</span>}
      </div>
      {!trusted && (
        <div className="flex shrink-0 items-center gap-2 border-b border-warn/50 bg-raised px-3 py-1.5 text-xs">
          <span className="min-w-0 flex-1">Allow {agy ? "Antigravity" : "Claude Code"} to run in this workspace for this mode?</span>
          <button type="button" className={primary} onClick={() => void useAssistant.getState().trust(template)}>Trust</button>
        </div>
      )}
      {chips.length > 0 && (
        <div className="flex shrink-0 flex-wrap gap-1 border-b border-line px-3 py-1.5" aria-label="Pinned context">
          {chips.map((c, i) => (
            <span key={`${c.label}-${i}`} className="flex items-center gap-1 rounded border border-line bg-surface px-1.5 py-px text-2xs">
              {c.label}
              <button type="button" aria-label={`Unpin ${c.label}`} className="text-faint hover:text-fg" onClick={() => useAgentContext.getState().unpin(i)}>×</button>
            </span>
          ))}
        </div>
      )}
      <Thread mode={mode} />
      {pid !== null && <div className="flex shrink-0 justify-end px-2 pb-1"><button type="button" className={btn} onClick={() => useAssistant.getState().stop()}>Stop</button></div>}
      <Composer placeholder={mode === "verifier" ? "What should be checked? (the open file is included)" : "What should be written or changed?"}
        busy={pid !== null || !trusted} onSend={(t) => useAssistant.getState().runAgent(t)} />
    </>
  );
}

function TerminalTab() {
  const request = useAssistant((s) => s.terminal);
  const templates = useCli((s) => s.templates);
  const status = useAssistant((s) => s.status);
  const [picked, setPicked] = useState<string | null>(null);
  const [run, setRun] = useState(0);
  useEffect(() => { void useCli.getState().load(); }, []);
  const id = request?.templateId ?? picked;
  const template = templates.find((t) => t.id === id);
  if (!template) {
    const choices = templates.filter((t) => ["agy", "claude", "claude-editor"].includes(t.id));
    return (
      <div className="grid gap-2 p-3 text-sm">
        <p className="text-dim">Interactive CLI sessions run in this workspace folder.</p>
        {choices.map((t) => (
          <button key={t.id} type="button" disabled={!t.available} className={`${btn} text-left`} onClick={() => setPicked(t.id)}>
            {t.label} {!t.available && <span className="text-faint">(not installed)</span>}
          </button>
        ))}
      </div>
    );
  }
  if (!template.trusted) {
    return (
      <div className="grid gap-2 p-3 text-sm">
        <p>Allow <strong>{template.label}</strong> to run in this workspace?</p>
        <div className="flex gap-2">
          <button type="button" className={primary} onClick={() => void useCli.getState().trust(template.id).then(() => useAssistant.getState().load())}>Trust &amp; run</button>
          <button type="button" className={btn} onClick={() => { setPicked(null); useAssistant.setState({ terminal: null }); }}>Cancel</button>
        </div>
      </div>
    );
  }
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 items-center gap-2 border-b border-line px-3 py-1 text-xs text-dim">
        <span className="min-w-0 flex-1 truncate">{template.label}{status?.agent === "antigravity" && template.id === "agy" && request ? " · request typed in" : ""}</span>
        <button type="button" className={btn} onClick={() => setRun((n) => n + 1)}>Restart</button>
        <button type="button" className={btn} onClick={() => { setPicked(null); useAssistant.setState({ terminal: null }); }}>Close</button>
      </div>
      <div className="min-h-0 flex-1">
        <Suspense fallback={<p className="p-3 text-sm text-faint">Starting…</p>}>
          <XTermView key={`${template.id}-${run}-${request?.nonce ?? 0}`} template={template} initialInput={request?.input}
            onExit={(code) => notify(`${template.label} exited${code === null ? "" : ` (${code})`}`)} />
        </Suspense>
      </div>
    </div>
  );
}

/** Right-hand Workspace Assistant: NotebookLM (grounded), Verifier and Editor modes. */
export function AssistantPanel() {
  const mode = useAssistant((s) => s.mode);
  const tab = useAssistant((s) => s.tab);
  const root = useWorkspace((s) => s.current?.root);
  useEffect(() => {
    useAssistant.getState().reset();
    void useAssistant.getState().load();
  }, [root]);
  const label = MODES.find((m) => m.id === mode)?.label ?? "NotebookLM";
  return (
    <aside aria-label="Workspace Assistant" className="flex h-full min-h-0 flex-col border-l border-line bg-surface">
      <header className="flex shrink-0 flex-wrap items-center gap-2 border-b border-line px-2 py-1.5">
        <Segmented label="Assistant mode" options={LABELS} value={label} onChange={(l) => useAssistant.getState().setMode(MODES.find((m) => m.label === l)?.id ?? "notebookLm")} />
        <div role="tablist" aria-label="Assistant view" className="ml-auto flex text-xs">
          {(["chat", "terminal"] as const).map((t) => (
            <button key={t} type="button" role="tab" aria-selected={tab === t} onClick={() => useAssistant.getState().setTab(t)}
              className={`px-2 py-1 ${tab === t ? "border-b-2 border-accent text-fg" : "text-dim hover:text-fg"}`}>{t === "chat" ? "Chat" : "Terminal"}</button>
          ))}
        </div>
        <button type="button" className="rounded px-1.5 text-faint hover:bg-hover hover:text-fg" title="Clear this mode's history" onClick={() => void useAssistant.getState().clear()}>Clear</button>
        <button type="button" aria-label="Close assistant" className="rounded px-1.5 text-faint hover:bg-hover hover:text-fg" onClick={() => useUi.getState().setAssistantOpen(false)}>×</button>
      </header>
      {tab === "terminal" ? <TerminalTab /> : mode === "notebookLm" ? <NotebookMode /> : <AgentMode mode={mode} />}
    </aside>
  );
}
