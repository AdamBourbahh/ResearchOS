import { create } from "zustand";
import type { IpcError } from "../bindings/IpcError";
import { toIpcError } from "../ipc/core";

export type ToastTone = "info" | "error";
export interface ToastAction { label: string; run: () => void }
export interface Toast { id: number; tone: ToastTone; message: string; code?: IpcError["code"]; action?: ToastAction }

interface ToastState {
  toasts: Toast[];
  push: (t: Omit<Toast, "id">) => void;
  dismiss: (id: number) => void;
}

let nextId = 1;
const TTL_MS = 6000;
const TTL_ACTION_MS = 12000;

export const useToasts = create<ToastState>((set, get) => ({
  toasts: [],
  push: (t) => {
    const id = nextId++;
    set({ toasts: [...get().toasts.slice(-3), { ...t, id }] });
    setTimeout(() => get().dismiss(id), t.action ? TTL_ACTION_MS : TTL_MS);
  },
  dismiss: (id) => set({ toasts: get().toasts.filter((x) => x.id !== id) }),
}));

let onAuthExpired: (() => void) | null = null;

/** Who shows the "renew login" banner instead of an error toast for `authExpired` errors. */
export function setAuthExpiredHandler(handler: (() => void) | null): void {
  onAuthExpired = handler;
}

export function reportError(e: unknown): void {
  const err = toIpcError(e);
  if (err.code === "cancelled") return;
  if (err.code === "authExpired" && onAuthExpired) {
    onAuthExpired();
    return;
  }
  useToasts.getState().push({ tone: "error", message: err.message, code: err.code });
}

export function notify(message: string, action?: ToastAction): void {
  useToasts.getState().push(action ? { tone: "info", message, action } : { tone: "info", message });
}
