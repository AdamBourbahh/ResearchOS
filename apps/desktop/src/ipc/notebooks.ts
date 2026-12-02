import { Channel } from "@tauri-apps/api/core";
import type { KernelEvent } from "../bindings/KernelEvent";
import type { KernelInfo } from "../bindings/KernelInfo";
import type { NbCell } from "../bindings/NbCell";
import type { NbDoc } from "../bindings/NbDoc";
import type { PythonEnv } from "../bindings/PythonEnv";
import { call } from "./core";

export const notebookOpen = (path: string) => call<NbDoc>("notebook_open", { path });
/** Writes cells (sources and outputs) atomically; rejects with `conflict` when the file changed since `baseMtime`. Resolves to the new mtime. */
export const notebookSave = (path: string, cells: NbCell[], baseMtime: number | null) => call<number>("notebook_save", { path, cells, baseMtime });
export const pythonEnvs = () => call<PythonEnv[]>("python_envs");
/** Starts (or returns) the kernel of `path`; `envId` null = the workspace's preferred environment. */
export const kernelStart = (path: string, envId: string | null) => call<KernelInfo>("kernel_start", { path, envId });
export const kernelStatus = (path: string) => call<KernelInfo | null>("kernel_status", { path });
/** Queues `code`; outputs, status and the final `done` arrive through `onEvent`. */
export function kernelExecute(path: string, cellId: string, code: string, onEvent: (e: KernelEvent) => void): Promise<void> {
  const channel = new Channel<KernelEvent>();
  channel.onmessage = onEvent;
  return call<void>("kernel_execute", { path, cellId, code, onEvent: channel });
}
export const kernelInterrupt = (path: string) => call<void>("kernel_interrupt", { path });
export const kernelRestart = (path: string) => call<KernelInfo>("kernel_restart", { path });
export const kernelShutdown = (path: string) => call<void>("kernel_shutdown", { path });
