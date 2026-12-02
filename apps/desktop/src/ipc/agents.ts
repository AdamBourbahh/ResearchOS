import { Channel } from "@tauri-apps/api/core";
import type { CliEvent } from "../bindings/CliEvent";
import type { CliSpawn } from "../bindings/CliSpawn";
import type { CliTemplate } from "../bindings/CliTemplate";
import type { McpStatus } from "../bindings/McpStatus";
import { call } from "./core";

export const cliTemplates = () => call<CliTemplate[]>("cli_templates");
export const cliTrust = (templateId: string) => call<CliTemplate>("cli_trust", { templateId });
export function cliSpawn(spawn: CliSpawn, onEvent: (e: CliEvent) => void): Promise<number> {
  const channel = new Channel<CliEvent>();
  channel.onmessage = onEvent;
  return call<number>("cli_spawn", { spawn, onEvent: channel });
}
export const cliWrite = (pid: number, data: string) => call<void>("cli_write", { pid, data });
export const cliResize = (pid: number, cols: number, rows: number) => call<void>("cli_resize", { pid, cols, rows });
export const cliKill = (pid: number) => call<void>("cli_kill", { pid });

export const mcpStatus = () => call<McpStatus>("mcp_status");
export const mcpSetTool = (name: string, enabled: boolean) => call<McpStatus>("mcp_set_tool", { name, enabled });
