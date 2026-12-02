import { useEffect, useState } from "react";
import type { AgentKind } from "../../bindings/AgentKind";
import { nlmPreferences } from "../../ipc/notebooklm";
import { useNotebookLm } from "../../stores/notebooklm";
import { reportError } from "../../stores/toast";
import { useWorkspace } from "../../stores/workspace";
import { btn, btnPrimary, field } from "../planner/ui";

const AGENTS: { id: AgentKind; label: string }[] = [
  { id: "claudeCode", label: "Claude Code (claude)" },
  { id: "antigravity", label: "Antigravity (agy)" },
];

/** `nlm` login health, the workspace's notebook link and its agent preference. */
export function NotebookLmSettings() {
  const health = useNotebookLm((s) => s.health);
  const binding = useNotebookLm((s) => s.binding);
  const notebooks = useNotebookLm((s) => s.notebooks);
  const loggingIn = useNotebookLm((s) => s.loggingIn);
  const workspaceName = useWorkspace((s) => s.current?.config.name ?? "");
  const [choice, setChoice] = useState("");
  const [title, setTitle] = useState(workspaceName);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const s = useNotebookLm.getState();
    void s.loadHealth();
    void s.loadBinding();
  }, []);
  useEffect(() => {
    if (health?.type === "authenticated") void useNotebookLm.getState().loadNotebooks();
  }, [health?.type]);
  useEffect(() => setTitle(workspaceName), [workspaceName]);

  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await fn();
    } finally {
      setBusy(false);
    }
  };

  if (!health) return <p className="text-sm text-faint">Checking the nlm CLI…</p>;
  if (health.type === "notInstalled") {
    return (
      <p className="text-sm text-dim">
        The <code>nlm</code> CLI was not found. Install it with <code>uv tool install notebooklm-mcp-cli</code>, then run <code>nlm login</code>.
      </p>
    );
  }
  return (
    <div className="grid gap-3 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <span className={`size-2 rounded-full ${health.type === "authenticated" ? "bg-ok" : "bg-warn"}`} aria-hidden="true" />
        {health.type === "authenticated" ? (
          <span className="text-dim">
            Signed in{health.account ? ` as ${health.account}` : ""}
            {health.usage?.windows.map((w) => <span key={w.window} className="ml-2 font-mono text-2xs tabular-nums text-faint">{w.window} {Math.round(w.percentRemaining)}% left</span>)}
          </span>
        ) : (
          <span className="text-dim">Login expired: {health.message}</span>
        )}
        <button type="button" className={btn} disabled={loggingIn} onClick={() => void useNotebookLm.getState().login()}>
          {loggingIn ? "Waiting for the browser…" : health.type === "authenticated" ? "Renew login" : "Renew Gemini Notebook Login"}
        </button>
      </div>

      {binding?.notebookId ? (
        <div className="flex flex-wrap items-center gap-2">
          <span>Linked to <strong>{binding.notebookTitle || binding.notebookId}</strong></span>
          <span className="text-faint">{Object.keys(binding.syncedSources).length} synced files</span>
          <button type="button" className={btn} disabled={busy} onClick={() => void run(() => useNotebookLm.getState().bind(null, null))}>Unlink</button>
        </div>
      ) : (
        <div className="grid gap-2">
          <div className="flex flex-wrap items-center gap-2">
            <select aria-label="Existing notebook" value={choice} onChange={(e) => setChoice(e.target.value)} className={`${field} min-w-[16rem]`}>
              <option value="">Choose a notebook…</option>
              {notebooks.map((n) => <option key={n.id} value={n.id}>{n.title || "(untitled)"} · {n.sourceCount} sources</option>)}
            </select>
            <button type="button" className={btn} disabled={!choice || busy} onClick={() => void run(() => useNotebookLm.getState().bind(choice, null))}>Link</button>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <input aria-label="New notebook title" value={title} onChange={(e) => setTitle(e.target.value)} className={`${field} min-w-[16rem]`} />
            <button type="button" className={btnPrimary} disabled={!title.trim() || busy} onClick={() => void run(() => useNotebookLm.getState().bind(null, title.trim()))}>Create notebook</button>
          </div>
        </div>
      )}

      {binding && (
        <label className="flex items-center gap-2">
          <span className="w-40 text-dim">Agent for Verifier/Editor</span>
          <select aria-label="Preferred agent" value={binding.preferredAgent} className={field}
            onChange={(e) => void nlmPreferences(e.target.value as AgentKind, binding.preferredPythonEnv)
              .then((b) => useNotebookLm.setState({ binding: b }), reportError)}>
            {AGENTS.map((a) => <option key={a.id} value={a.id}>{a.label}</option>)}
          </select>
        </label>
      )}
    </div>
  );
}
