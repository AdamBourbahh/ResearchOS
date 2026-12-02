import { invoke } from "@tauri-apps/api/core";
import type { IpcError } from "../bindings/IpcError";
import type { IpcErrorCode } from "../bindings/IpcErrorCode";

const CODES: readonly IpcErrorCode[] = [
  "invalidInput", "notFound", "conflict", "io", "parse", "storage", "network", "cancelled", "internal", "authExpired",
];

export function isIpcError(e: unknown): e is IpcError {
  if (typeof e !== "object" || e === null) return false;
  const r = e as Record<string, unknown>;
  return typeof r.message === "string" && typeof r.code === "string" && (CODES as readonly string[]).includes(r.code);
}

/** Normalise anything a rejected invoke can throw into an IpcError. */
export function toIpcError(e: unknown): IpcError {
  if (isIpcError(e)) return e;
  if (e instanceof Error) return { code: "internal", message: e.message };
  return { code: "internal", message: typeof e === "string" ? e : "Unknown error" };
}

/** Single entry point for every Rust command; rejects with IpcError. */
export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (e) {
    throw toIpcError(e);
  }
}