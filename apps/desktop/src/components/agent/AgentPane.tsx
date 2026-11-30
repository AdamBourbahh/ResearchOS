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
  useEffect(() => {
    const a = useAgent.getState();
    void a.loadProviders();
    void a.loadSessions();
  }, []);

  return (
    <div className="flex h-full min-h-0 flex-col">
      <nav aria-label="Agent views" className="flex shrink-0 gap-1 border-b border-line px-3 py-1.5">
        {TABS.map((t) => (
          <button
            key={t.id}
            type="button"
            aria-current={tab === t.id ? "page" : undefined}
            onClick={() => usePanes.getState().showAgent(t.id)}
            className={`rounded border border-line-strong px-2 py-1 text-xs text-dim hover:bg-hover ${tab === t.id ? "bg-accent-dim text-fg" : ""}`}
          >
            {t.label}
          </button>
        ))}
      </nav>
      <div className="min-h-0 flex-1">
        {tab === "chat" ? (
          <div className="flex h-full min-h-0">
            <aside aria-label="Chats and CLI agents" className="w-[232px] max-w-[42%] shrink-0 border-r border-line">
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
