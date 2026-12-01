import { Channel } from "@tauri-apps/api/core";
import type { AgentEvent } from "../bindings/AgentEvent";
import type { AgentSession } from "../bindings/AgentSession";
import type { AgentSessionCreate } from "../bindings/AgentSessionCreate";
import type { AgentSessionSummary } from "../bindings/AgentSessionSummary";
import type { AgentTranscript } from "../bindings/AgentTranscript";
import type { CliEvent } from "../bindings/CliEvent";
import type { CliSpawn } from "../bindings/CliSpawn";
import type { CliTemplate } from "../bindings/CliTemplate";
import type { ContextChip } from "../bindings/ContextChip";
import type { ContextEstimate } from "../bindings/ContextEstimate";
import type { LedgerSummary } from "../bindings/LedgerSummary";
import type { McpStatus } from "../bindings/McpStatus";
import type { ProviderStatus } from "../bindings/ProviderStatus";
import type { SessionId } from "../bindings/SessionId";
import { call } from "./core";

export const agentProviders = () => call<ProviderStatus[]>("agent_providers");
/** The key goes straight to the OS keystore in Rust; callers must not retain it. */
export const agentKeySet = (providerId: string, key: string) => call<void>("agent_key_set", { providerId, key });
export const agentKeyDelete = (providerId: string) => call<void>("agent_key_delete", { providerId });
export const agentSessions = () => call<AgentSessionSummary[]>("agent_sessions");
export const agentSessionCreate = (create: AgentSessionCreate) => call<AgentSession>("agent_session_create", { create });
export const agentSessionGet = (id: SessionId) => call<AgentTranscript>("agent_session_get", { id });
export const agentSessionRename = (id: SessionId, title: string) => call<AgentSession>("agent_session_rename", { id, title });
export const agentSessionDelete = (id: SessionId) => call<boolean>("agent_session_delete", { id });
export const agentEstimate = (id: SessionId, chips: ContextChip[], draft: string) =>
  call<ContextEstimate>("agent_estimate", { id, chips, draft });
export const agentCancel = (id: SessionId) => call<void>("agent_cancel", { id });
export const agentLedger = (since: number | null) => call<LedgerSummary>("agent_ledger", { since });

/** Streams the turn through `onEvent`; resolves when the command returns. */
export function agentSend(id: SessionId, text: string, chips: ContextChip[], onEvent: (e: AgentEvent) => void): Promise<void> {
  const channel = new Channel<AgentEvent>();
  channel.onmessage = onEvent;
  return call<void>("agent_send", { id, text, chips, onEvent: channel });
}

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
