import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { canDrop } from "../../lib/files/ops";
import { useFiles } from "../../stores/files";

const THRESHOLD = 5;
const OVER = "data-drop-over";

export interface DragState { paths: string[]; x: number; y: number }

const folderUnder = (target: EventTarget | null): HTMLElement | null =>
  target instanceof Element ? target.closest<HTMLElement>("[data-drop-folder]") : null;

/**
 * Pointer-based drag and drop between folders. HTML5 drag events are disabled by Tauri's native
 * drag-drop handler on Windows, so rows, tree nodes and breadcrumbs mark themselves with
 * `data-drop-folder="<path>"` ("" = root) and this hook resolves the drop from the pointer target.
 */
export function useRowDrag() {
  const [drag, setDrag] = useState<DragState | null>(null);
  const cleanup = useRef<(() => void) | null>(null);
  const suppressClick = useRef(false);

  useEffect(() => () => cleanup.current?.(), []);

  const start = useCallback((e: ReactPointerEvent, path: string) => {
    if (e.button !== 0) return;
    const state = useFiles.getState();
    const paths = state.sel.selected.has(path) ? [...state.sel.selected] : [path];
    const origin = { x: e.clientX, y: e.clientY };
    let active = false;
    let over: HTMLElement | null = null;
    const mark = (el: HTMLElement | null, ok: boolean) => {
      if (over && over !== el) over.removeAttribute(OVER);
      over = ok ? el : null;
      over?.setAttribute(OVER, "true");
    };
    const onMove = (ev: PointerEvent) => {
      if (!active && Math.hypot(ev.clientX - origin.x, ev.clientY - origin.y) < THRESHOLD) return;
      active = true;
      setDrag({ paths, x: ev.clientX, y: ev.clientY });
      const el = folderUnder(ev.target);
      mark(el, !!el && canDrop(paths, el.dataset.dropFolder ?? ""));
    };
    const finish = (drop: boolean, ev?: PointerEvent) => {
      cleanup.current?.();
      cleanup.current = null;
      if (!active) return;
      suppressClick.current = true;
      setTimeout(() => { suppressClick.current = false; }, 0);
      setDrag(null);
      const el = ev ? folderUnder(ev.target) : null;
      const target = el?.dataset.dropFolder;
      if (drop && target !== undefined && canDrop(paths, target)) void useFiles.getState().runOp({ type: "move", paths, target });
    };
    const onUp = (ev: PointerEvent) => finish(true, ev);
    const onKey = (ev: KeyboardEvent) => { if (ev.key === "Escape") finish(false); };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("keydown", onKey);
    cleanup.current = () => {
      mark(null, false);
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("keydown", onKey);
    };
  }, []);

  /** True right after a drag finished, so the trailing click does not change the selection. */
  const dragged = useCallback(() => suppressClick.current, []);
  return { drag, start, dragged };
}

/** Floating label that follows the pointer while dragging. */
export const dragLabel = (d: DragState, firstName: string): string => (d.paths.length === 1 ? firstName : `${d.paths.length} items`);
