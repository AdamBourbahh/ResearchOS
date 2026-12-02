import { Channel } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { IndexEvent } from "../bindings/IndexEvent";
import type { IndexStats } from "../bindings/IndexStats";
import type { Workspace } from "../bindings/Workspace";
import type { WorkspaceId } from "../bindings/WorkspaceId";
import type { WorkspaceKind } from "../bindings/WorkspaceKind";
import type { WorkspaceSummary } from "../bindings/WorkspaceSummary";
import type { CommandEntry } from "../bindings/CommandEntry";
import { call, toIpcError } from "./core";

export const workspaceList = () => call<WorkspaceSummary[]>("workspace_list");
export const workspaceCurrent = () => call<Workspace | null>("workspace_current");
/** `root` null creates the workspace in a new folder of the library. */
export const workspaceCreate = (args: { root: string | null; name: string; kind: WorkspaceKind }) =>
  call<Workspace>("workspace_create", args);
export const workspaceOpen = (root: string) => call<Workspace>("workspace_open", { root });
export const workspaceForget = (id: WorkspaceId) => call<boolean>("workspace_forget", { id });
export const indexStatus = () => call<IndexStats>("index_status");
export const commandsRegister = (commands: CommandEntry[]) => call<void>("commands_register", { commands });
export const appReady = () => call<number>("app_ready");

/** Subscribe to indexer events for the currently open workspace (call after every open/create). */
export function workspaceEvents(onEvent: (e: IndexEvent) => void): Promise<void> {
  const channel = new Channel<IndexEvent>();
  channel.onmessage = onEvent;
  return call<void>("workspace_events", { onEvent: channel });
}

/** Native folder picker; null when cancelled. */
export async function pickFolder(): Promise<string | null> {
  try {
    const r = await open({ directory: true, multiple: false });
    return typeof r === "string" ? r : null;
  } catch (e) {
    throw toIpcError(e);
  }
}