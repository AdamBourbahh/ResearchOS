import { useEffect } from "react";
import { formatArgv } from "../../stores/cli";
import { useAgent } from "../../stores/agent";
import { notify } from "../../stores/toast";
import { useWorkspace } from "../../stores/workspace";

export async function copyText(text: string, done: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    notify(done);
    return true;
  } catch {
    notify("Could not copy. Select the text and copy it manually.");
    return false;
  }
}

export function McpView() {
  const mcp = useAgent((s) => s.mcp);
  const allowWrite = useWorkspace((s) => s.current?.config.agentRules.allowWriteTools ?? false);
  useEffect(() => {
    void useAgent.getState().loadMcp();
  }, []);

  if (!mcp) return <p className="px-4 py-4 text-sm text-faint">Loading{"…"}</p>;
  return (
    <div className="h-full overflow-auto">
      <section className="border-b border-line px-4 py-3">
        <h3 className="mb-1 text-xs font-medium text-dim">Launch command</h3>
        <code className="selectable block overflow-x-auto rounded border border-line bg-bg px-2.5 py-1.5 font-mono text-xs">{formatArgv(mcp.command)}</code>
        <div className="mt-2 flex items-center gap-2">
          <button type="button" onClick={() => void copyText(mcp.configJson, "MCP config copied")} className="rounded border border-line-strong px-2.5 py-1 text-xs hover:bg-hover">Copy config</button>
          <span className="text-xs text-faint">Paste into an MCP client such as Claude Desktop or Codex.</span>
        </div>
      </section>
      <section className="px-4 py-3">
        <h3 className="mb-1 text-xs font-medium text-dim">Tools exposed to agents</h3>
        <ul>
          {mcp.tools.map((t) => {
            const blocked = t.write && !allowWrite;
            return (
              <li key={t.name} className="flex items-start gap-3 border-t border-line py-1.5 first:border-t-0">
                <input
                  id={`mcp-${t.name}`}
                  type="checkbox"
                  role="switch"
                  aria-label={t.name}
                  checked={t.enabled}
                  onChange={(e) => void useAgent.getState().setMcpTool(t.name, e.target.checked)}
                  className="mt-0.5 accent-[var(--color-accent)]"
                />
                <label htmlFor={`mcp-${t.name}`} className="min-w-0 flex-1">
                  <span className="flex items-center gap-2">
                    <span className="font-mono text-sm">{t.name}</span>
                    {t.write && <span className="rounded border border-warn/60 px-1 font-mono text-2xs text-warn">write</span>}
                  </span>
                  <span className="block text-xs text-dim">{t.description}</span>
                  {blocked && (
                    <span className="block text-xs text-warn">
                      {t.enabled ? "Switched on, but blocked: " : "Blocked: "}write tools also need {"“"}allow write tools{"”"} in this workspace{"’"}s agent rules.
                    </span>
                  )}
                </label>
              </li>
            );
          })}
        </ul>
      </section>
    </div>
  );
}
