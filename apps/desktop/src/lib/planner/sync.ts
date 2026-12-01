import { subscribeApp } from "../bus";

const listeners = new Set<() => void>();

/** Planner data changed (task status, index pass, import): panes reload. */
export function onPlannerChange(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

export function emitPlannerChange(): void {
  for (const fn of [...listeners]) fn();
}

/** Forward indexer passes (files edited elsewhere) to the planner panes, debounced. */
export function installPlannerSync(delayMs = 400): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const off = subscribeApp((e) => {
    if (e.type !== "index") return;
    clearTimeout(timer);
    timer = setTimeout(emitPlannerChange, delayMs);
  });
  return () => {
    off();
    clearTimeout(timer);
  };
}
