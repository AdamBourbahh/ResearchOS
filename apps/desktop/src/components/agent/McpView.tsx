import { useEffect } from "react";
import { useAgent } from "../../stores/agent";
import { formatArgv } from "../../stores/cli";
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
  const cmdText = formatArgv(mcp.command);
  const activeCount = mcp.tools.filter((t) => t.effective ?? (t.enabled && (!t.write || allowWrite))).length;

  return (
    <div className="h-full overflow-auto">
      <section className="border-b border-line bg-surface/50 px-4 py-3">
        <h3 className="mb-1 text-xs font-medium text-dim">Launch command</h3>
        <code className="selectable block overflow-x-auto rounded border border-line bg-bg px-2.5 py-1.5 font-mono text-xs">{cmdText}</code>
        <div className="mt-2 flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => void copyText(mcp.configJson, "MCP config copied")}
            className="rounded border border-line-strong bg-raised px-2.5 py-1 text-xs hover:bg-hover"
          >
            Copy config
          </button>
          <button
            type="button"
            onClick={() => void copyText(cmdText, "Launch command copied")}
            className="rounded border border-line px-2.5 py-1 text-xs text-dim hover:bg-hover hover:text-fg"
          >
            Copy command
          </button>
          <span className="text-xs text-faint">Paste into an MCP client such as Claude Desktop, Cursor or Codex.</span>
        </div>
      </section>
      <section className="px-4 py-3">
        <div className="mb-1.5 flex items-baseline justify-between">
          <h3 className="text-xs font-medium text-dim">Tools exposed to agents</h3>
          <span className="font-mono text-2xs tabular-nums text-faint">{activeCount} / {mcp.tools.length} active</span>
        </div>
        <ul>
          {mcp.tools.map((t) => {
            const blocked = t.write && !allowWrite;
            const effective = t.effective ?? (t.enabled && !blocked);
            return (
              <li key={t.name} className="flex items-start gap-3 border-t border-line py-2 first:border-t-0">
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
                    <span className={`ml-auto font-mono text-2xs ${effective ? "text-ok" : blocked && t.enabled ? "text-warn" : "text-faint"}`}>
                      {effective ? "active" : blocked && t.enabled ? "rule-gated" : "off"}
                    </span>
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
