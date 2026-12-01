import { useEffect } from "react";
import type { AgentTab } from "../../lib/paneTree";
import { useAgent } from "../../stores/agent";
import { usePanes } from "../../stores/panes";
import { ChatView } from "./ChatView";
import { LedgerView } from "./LedgerView";
import { McpView } from "./McpView";
import { SessionRail } from "./SessionRail";

const TABS: readonly { id: AgentTab; label: string }[] = [
  { id: "chat", label: "Chat" },
  { id: "ledger", label: "Cost ledger" },
  { id: "mcp", label: "MCP server" },
];

export default function AgentPane({ tab }: { tab: AgentTab }) {
  const sessionCount = useAgent((s) => s.sessions.length);
  const activeMcp = useAgent((s) => (s.mcp ? s.mcp.tools.filter((t) => t.effective).length : null));

  useEffect(() => {
    const a = useAgent.getState();
    void a.loadProviders();
    void a.loadSessions();
  }, []);

  return (
    <div className="flex h-full min-h-0 flex-col bg-bg">
      <nav aria-label="Agent views" className="flex h-8 shrink-0 items-stretch gap-1 border-b border-line bg-surface px-3">
        {TABS.map((t) => {
          const active = tab === t.id;
          const badge = t.id === "chat" && sessionCount > 0
            ? String(sessionCount)
            : t.id === "mcp" && activeMcp !== null
              ? String(activeMcp)
              : null;
          return (
            <button
              key={t.id}
              type="button"
              aria-current={active ? "page" : undefined}
              onClick={() => usePanes.getState().showAgent(t.id)}
              className={`flex items-center gap-1.5 border-b-2 px-2.5 text-xs transition-colors ${
                active ? "border-accent font-medium text-fg" : "border-transparent text-dim hover:text-fg"
              }`}
            >
              <span>{t.label}</span>
              {badge !== null && (
                <span className="rounded bg-raised px-1 py-px font-mono text-2xs tabular-nums text-faint">{badge}</span>
              )}
            </button>
          );
        })}
      </nav>
      <div className="min-h-0 flex-1">
        {tab === "chat" ? (
          <div className="flex h-full min-h-0">
            <aside aria-label="Chats and CLI agents" className="w-[244px] max-w-[42%] shrink-0 border-r border-line">
              <SessionRail />
            </aside>
            <div className="min-w-0 flex-1"><ChatView /></div>
          </div>
        ) : tab === "ledger" ? (
          <LedgerView />
        ) : (
          <McpView />
        )}
      </div>
    </div>
  );
}
