import { create } from "zustand";
import type { McpStatus } from "../bindings/McpStatus";
import { mcpSetTool, mcpStatus } from "../ipc/agents";
import { reportError } from "./toast";

interface McpState {
  mcp: McpStatus | null;
  load: () => Promise<void>;
  setTool: (name: string, enabled: boolean) => Promise<void>;
  reset: () => void;
}

/** The workspace's `all-in-one-mcp` server: launch command, client config and tool switches. */
export const useMcp = create<McpState>((set) => ({
  mcp: null,
  load: async () => {
    try {
      set({ mcp: await mcpStatus() });
    } catch (e) {
      reportError(e);
    }
  },
  setTool: async (name, enabled) => {
    try {
      set({ mcp: await mcpSetTool(name, enabled) });
    } catch (e) {
      reportError(e);
    }
  },
  reset: () => set({ mcp: null }),
}));
