/** Tiny pub/sub for "the workspace data changed" signals shared by the editor, backlinks and graph. */
export type AppEvent =
  | { type: "entity"; entity: import("../bindings/EntityRef").EntityRef }
  /** Indexer pass finished; `paths` null = unknown / everything. */
  | { type: "index"; paths: string[] | null }
  /** The editor wrote a note. */
  | { type: "saved"; id: string }
  | { type: "study-reviewed" }
  /** Header button / key asking a graph pane to fit its view. */
  | { type: "graph-fit"; leafId: string };

type Listener = (e: AppEvent) => void;
const listeners = new Set<Listener>();

export function subscribeApp(fn: Listener): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

export function emitApp(e: AppEvent): void {
  for (const fn of [...listeners]) fn(e);
}

const flushers = new Map<() => Promise<void>, () => Promise<void>>();

/** Editors register here so unsaved text is written before the workspace changes underneath them. */
export function registerFlush(fn: () => Promise<void>, beforeFileChange = fn): () => void {
  flushers.set(fn, beforeFileChange);
  return () => flushers.delete(fn);
}

export async function flushAll(): Promise<void> {
  await Promise.all([...flushers.keys()].map((f) => f().catch(() => undefined)));
}

export async function flushBeforeFileChange(): Promise<void> {
  await Promise.all([...flushers.values()].map((f) => f()));
}
