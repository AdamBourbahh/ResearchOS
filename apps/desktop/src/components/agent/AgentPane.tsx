import { McpView } from "./McpView";

/** Agent tools: the workspace's MCP server for local CLI agents. */
export default function AgentPane() {
  return (
    <div className="flex h-full min-h-0 flex-col bg-bg">
      <header className="flex h-8 shrink-0 items-center border-b border-line bg-surface px-3 text-xs font-medium text-dim">MCP server</header>
      <div className="min-h-0 flex-1"><McpView /></div>
    </div>
  );
}
