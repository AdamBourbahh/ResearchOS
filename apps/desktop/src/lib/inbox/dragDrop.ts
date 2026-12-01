import type { InboxCapture } from "../../bindings/InboxCapture";

/** Subset of the Tauri v2 `DragDropEvent` payload that routing needs. */
export type DropEvent =
  | { type: "enter"; paths: string[] }
  | { type: "over" }
  | { type: "drop"; paths: string[] }
  | { type: "leave" };

export interface DropRouter {
  /** Drag hovering over the window (shows the overlay). */
  setActive: (active: boolean) => void;
  /** Files dropped: capture them into the Inbox. */
  capture: (capture: InboxCapture) => void;
}

/** Hover feedback while dragging; a drop becomes one `files` capture. Empty drops are ignored. */
export function routeDropEvent(event: DropEvent, router: DropRouter): void {
  switch (event.type) {
    case "enter": return router.setActive(event.paths.length > 0);
    case "over": return;
    case "leave": return router.setActive(false);
    case "drop":
      router.setActive(false);
      if (event.paths.length) router.capture({ type: "files", paths: event.paths });
  }
}

export type Listen = (handler: (event: { payload: DropEvent }) => void) => Promise<() => void>;

/** Tauri's window-level OS drag-drop listener; the loader keeps the module out of tests. */
const tauriListen: Listen = async (handler) => {
  const { getCurrentWebview } = await import("@tauri-apps/api/webview");
  return getCurrentWebview().onDragDropEvent(handler);
};

/** Listen for OS file drops anywhere on the window; returns the cleanup. */
export function installDropRouting(router: DropRouter, listen: Listen = tauriListen): () => void {
  let off: (() => void) | undefined;
  let stopped = false;
  void listen((e) => routeDropEvent(e.payload, router)).then(
    (fn) => { if (stopped) fn(); else off = fn; },
    () => undefined, // plain-browser dev: no Tauri window
  );
  return () => {
    stopped = true;
    off?.();
  };
}
