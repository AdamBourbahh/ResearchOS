import { Component, lazy, Suspense, useEffect, useRef, useState, type ReactNode } from "react";
import type { CliMode } from "../../bindings/CliMode";
import type { CliTemplate } from "../../bindings/CliTemplate";
import { cliKill, cliSpawn } from "../../ipc/agents";
import { freshTurn, reduceTurn, type Turn } from "../../lib/agentStream";
import { formatArgv, useCli } from "../../stores/cli";
import { usePanes } from "../../stores/panes";
import { reportError } from "../../stores/toast";
import { useWorkspace } from "../../stores/workspace";
import { Segmented } from "../Segmented";
import { LiveTurn } from "./TurnView";

const XTermView = lazy(() => import("./XTermView"));
const btn = "rounded border border-line-strong px-2.5 py-1 text-xs hover:bg-hover disabled:opacity-40";

class TerminalBoundary extends Component<{ children: ReactNode; onRetry: () => void }, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  render() {
    if (!this.state.failed) return this.props.children;
    return (
      <div role="alert" className="space-y-2 p-4 text-sm">
        <p className="text-err">The terminal could not start.</p>
        <button type="button" className={btn} onClick={this.props.onRetry}>Reload terminal</button>
      </div>
    );
  }
}

export function argvFor(t: CliTemplate, mode: CliMode): string[] {
  return mode === "structured" && t.structured ? t.structured : t.terminal;
}

/** Non-modal: shows exactly what will run and where, before anything is spawned. */
export function TrustCard({ template, mode, cwd, onRun, onCancel }: { template: CliTemplate; mode: CliMode; cwd: string; onRun: () => void; onCancel: () => void }) {
  return (
    <section aria-label="Trust this command" className="m-4 max-w-[72ch] rounded-lg border border-warn/60 bg-raised">
      <h3 className="border-b border-line px-3 py-2 text-sm font-medium">Run {template.label} in this workspace?</h3>
      <dl className="grid grid-cols-[5.5rem_1fr] gap-x-3 gap-y-1.5 px-3 py-2.5 text-sm">
        <dt className="text-faint">Command</dt>
        <dd data-testid="trust-argv" className="selectable break-all rounded border border-line bg-bg px-2 py-1 font-mono text-xs">{formatArgv(argvFor(template, mode))}</dd>
        <dt className="text-faint">Directory</dt>
        <dd data-testid="trust-cwd" className="selectable break-all font-mono text-xs">{cwd}</dd>
      </dl>
      <p className="px-3 pb-2 text-xs text-dim">
        The program runs with your user permissions and can read and change files in this folder. Trust is remembered for this exact command and workspace.
      </p>
      <div className="flex gap-2 border-t border-line px-3 py-2">
        <button type="button" onClick={onRun} className="rounded-md bg-accent px-3 py-1 text-xs font-medium text-accent-fg hover:opacity-90">Trust &amp; run</button>
        <button type="button" onClick={onCancel} className="rounded-md px-3 py-1 text-xs text-dim hover:text-fg">Cancel</button>
      </div>
    </section>
  );
}

function Chooser() {
  const templates = useCli((s) => s.templates);
  const loaded = useCli((s) => s.loaded);
  return (
    <div className="p-4">
      <h3 className="mb-1 text-sm font-medium">Choose a CLI agent</h3>
      <p className="mb-3 text-xs text-dim">Runs inside your workspace directory with the ResearchOS MCP server wired in.</p>
      {loaded && templates.length === 0 && <p className="text-sm text-faint">No CLI templates are configured.</p>}
      <ul className="flex max-w-[56ch] flex-col gap-1.5">
        {templates.map((t) => (
          <li key={t.id}>
            <button
              type="button"
              disabled={!t.available}
              onClick={() => usePanes.getState().showCli(t.id)}
              className="flex w-full items-center gap-2.5 rounded-md border border-line bg-raised px-3 py-2 text-left hover:border-line-strong hover:bg-hover disabled:opacity-50"
            >
              <span className={`size-2 rounded-full ${t.available ? "bg-ok" : "bg-faint"}`} aria-hidden="true" />
              <span className="min-w-0 flex-1">
                <span className="block text-sm font-medium text-fg">{t.label}</span>
                <span className="block truncate font-mono text-2xs text-faint">{formatArgv(t.terminal)}</span>
              </span>
              <span className="shrink-0 font-mono text-2xs text-faint">{!t.available ? "not on PATH" : t.trusted ? "trusted" : "needs trust"}</span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

function ExitBar({ code, onRestart }: { code: number | null; onRestart: () => void }) {
  return (
    <div role="status" className="flex shrink-0 items-center gap-3 border-t border-line bg-surface px-3 py-1.5 text-sm">
      <span className={`font-mono text-xs tabular-nums ${code === 0 ? "text-ok" : "text-warn"}`}>{code === null ? "Exited (no exit code)" : `Exited with code ${code}`}</span>
      <button type="button" onClick={onRestart} className={btn}>Restart</button>
      <button type="button" onClick={() => usePanes.getState().showCli(null)} className="text-xs text-dim hover:text-fg">Switch agent</button>
    </div>
  );
}

/** Structured mode: one prompt in, the agent's events rendered like a chat turn. */
function StructuredRun({ template, onExit }: { template: CliTemplate; onExit: (code: number | null) => void }) {
  const [prompt, setPrompt] = useState("");
  const [turn, setTurn] = useState<Turn | null>(null);
  const pid = useRef<number | null>(null);
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
      if (pid.current !== null) void cliKill(pid.current).catch(() => undefined);
    };
  }, []);

  const run = () => {
    if (prompt.trim() === "" || turn?.status === "streaming") return;
    setTurn(freshTurn());
    void cliSpawn({ templateId: template.id, mode: "structured", prompt: prompt.trim(), cols: 80, rows: 24 }, (ev) => {
      if (!live.current) return;
      if (ev.type === "agent") setTurn((t) => reduceTurn(t ?? freshTurn(), ev.event));
      else if (ev.type === "exited") {
        pid.current = null;
        setTurn((t) => (t && t.status === "streaming" ? { ...t, status: "done" } : t));
        onExit(ev.code);
      }
    }).then((id) => { pid.current = id; }, (e) => { reportError(e); setTurn(null); });
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="min-h-0 flex-1 overflow-auto py-2">{turn ? <LiveTurn turn={turn} /> : <p className="px-4 py-6 text-center text-sm text-faint">Enter a prompt. {template.label} runs once and streams its answer here.</p>}</div>
      <div className="flex shrink-0 items-end gap-2 border-t border-line bg-surface px-3 py-2">
        <textarea
          aria-label="Prompt"
          rows={2}
          value={prompt}
          onChange={(e) => setPrompt(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              run();
            }
          }}
          className="selectable min-h-[2.75rem] flex-1 resize-none rounded-md border border-line-strong bg-bg px-2.5 py-1.5 text-base focus:border-accent"
        />
        <button type="button" onClick={run} disabled={prompt.trim() === "" || turn?.status === "streaming"} className="h-8 rounded-md bg-accent px-3 text-sm font-medium text-accent-fg disabled:opacity-40">Run</button>
      </div>
    </div>
  );
}

export default function CliPane({ templateId }: { templateId: string | null }) {
  const templates = useCli((s) => s.templates);
  const loaded = useCli((s) => s.loaded);
  const cwd = useWorkspace((s) => s.current?.root ?? "");
  const template = templates.find((t) => t.id === templateId);
  const [mode, setMode] = useState<CliMode>("terminal");
  const [phase, setPhase] = useState<"idle" | "running" | "exited">("idle");
  const [code, setCode] = useState<number | null>(null);
  const [run, setRun] = useState(0);

  useEffect(() => {
    void useCli.getState().load();
  }, []);
  useEffect(() => {
    setPhase("idle");
    setMode("terminal");
  }, [templateId]);

  if (!templateId) return <Chooser />;
  if (!template) return <p className="px-4 py-3 text-sm text-faint">{loaded ? "This CLI template no longer exists." : "Loading…"}</p>;

  const canStructured = template.structured !== null;
  const start = () => {
    setCode(null);
    setRun((n) => n + 1);
    setPhase("running");
  };
  const trustAndRun = async () => {
    const ok = await useCli.getState().trust(template.id);
    if (ok) start();
  };

  if (phase === "idle") {
    return (
      <div className="h-full overflow-auto">
        {canStructured && (
          <div className="flex items-center gap-2 px-4 pt-3 text-xs text-dim">
            Mode <Segmented label="Mode" value={mode} options={["terminal", "structured"] as const} onChange={setMode} />
          </div>
        )}
        {!template.trusted ? (
          <TrustCard template={template} mode={mode} cwd={cwd} onRun={() => void trustAndRun()} onCancel={() => usePanes.getState().showCli(null)} />
        ) : (
          <div className="px-4 py-3">
            <p className="mb-2 font-mono text-xs text-dim">{formatArgv(argvFor(template, mode))}</p>
            <div className="flex items-center gap-2">
              <button type="button" onClick={start} className="rounded-md bg-accent px-3 py-1 text-xs font-medium text-accent-fg hover:opacity-90">Start {template.label}</button>
              <button type="button" onClick={() => usePanes.getState().showCli(null)} className="rounded-md px-2.5 py-1 text-xs text-dim hover:text-fg">Switch agent</button>
            </div>
          </div>
        )}
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex h-8 shrink-0 items-center gap-2 border-b border-line bg-surface px-3 text-xs">
        <span className={`size-1.5 rounded-full ${phase === "running" ? "bg-ok" : "bg-faint"}`} aria-hidden="true" />
        <span className="font-medium text-fg">{template.label}</span>
        <span className="rounded border border-line bg-bg px-1.5 py-px font-mono text-2xs text-dim">{mode}</span>
        {cwd && <span className="min-w-0 truncate font-mono text-2xs text-faint">{cwd}</span>}
        <button
          type="button"
          onClick={() => usePanes.getState().showCli(null)}
          className="ml-auto shrink-0 rounded px-2 py-0.5 text-xs text-dim hover:bg-hover hover:text-fg"
        >
          Switch agent
        </button>
      </header>
      <div className="min-h-0 flex-1">
        <Suspense fallback={<p className="px-4 py-3 text-sm text-faint">Loading terminal{"…"}</p>}>
          {mode === "terminal" ? (
            <TerminalBoundary key={run} onRetry={start}>
              <XTermView template={template} onExit={(c) => { setCode(c); setPhase("exited"); }} />
            </TerminalBoundary>
          ) : (
            <StructuredRun key={run} template={template} onExit={(c) => { setCode(c); setPhase("exited"); }} />
          )}
        </Suspense>
      </div>
      {phase === "exited" && <ExitBar code={code} onRestart={start} />}
    </div>
  );
}
