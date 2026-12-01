/** Multi-select model over an ordered list of paths (click, shift-range, ctrl-toggle, keyboard). */
export interface Selection {
  /** Index where a shift-range starts. */
  anchor: number;
  /** Index of the focused row. */
  cursor: number;
  selected: ReadonlySet<string>;
}

export const EMPTY_SELECTION: Selection = { anchor: 0, cursor: 0, selected: new Set() };

export interface Modifiers { shift: boolean; ctrl: boolean }

const clamp = (i: number, n: number) => Math.max(0, Math.min(n - 1, i));
const range = (paths: readonly string[], a: number, b: number) => paths.slice(Math.min(a, b), Math.max(a, b) + 1);

/** Pointer click on row `index`. */
export function clickSelect(sel: Selection, paths: readonly string[], index: number, mod: Modifiers): Selection {
  const path = paths[index];
  if (path === undefined) return sel;
  if (mod.shift) return { anchor: sel.anchor, cursor: index, selected: new Set(range(paths, sel.anchor, index)) };
  if (mod.ctrl) {
    const selected = new Set(sel.selected);
    if (!selected.delete(path)) selected.add(path);
    return { anchor: index, cursor: index, selected };
  }
  return { anchor: index, cursor: index, selected: new Set([path]) };
}

/** Arrow-key movement; shift extends the range from the anchor, plain movement selects the new row. */
export function moveSelect(sel: Selection, paths: readonly string[], delta: number, extend: boolean): Selection {
  if (!paths.length) return EMPTY_SELECTION;
  const cursor = clamp(sel.cursor + delta, paths.length);
  if (extend) return { anchor: sel.anchor, cursor, selected: new Set(range(paths, sel.anchor, cursor)) };
  return { anchor: cursor, cursor, selected: new Set([paths[cursor] as string]) };
}

/** Jump to the first or last row (Home / End). */
export const edgeSelect = (sel: Selection, paths: readonly string[], end: boolean, extend: boolean): Selection =>
  moveSelect(sel, paths, end ? paths.length : -paths.length, extend);

/** Ctrl+Space: toggle the focused row without moving. */
export function toggleCursor(sel: Selection, paths: readonly string[]): Selection {
  const path = paths[sel.cursor];
  if (path === undefined) return sel;
  const selected = new Set(sel.selected);
  if (!selected.delete(path)) selected.add(path);
  return { ...sel, anchor: sel.cursor, selected };
}

export function selectAll(sel: Selection, paths: readonly string[]): Selection {
  return { anchor: 0, cursor: clamp(sel.cursor, paths.length), selected: new Set(paths) };
}

/** Keep the selection valid after the list changed (rows removed, renamed, reloaded). */
export function reconcile(sel: Selection, paths: readonly string[]): Selection {
  const present = new Set(paths);
  const selected = new Set([...sel.selected].filter((p) => present.has(p)));
  const cursor = clamp(sel.cursor, paths.length);
  if (selected.size === sel.selected.size && cursor === sel.cursor) return sel;
  return { anchor: clamp(sel.anchor, paths.length), cursor, selected };
}

/** Selected paths in list order. */
export const selectedPaths = (sel: Selection, paths: readonly string[]): string[] => paths.filter((p) => sel.selected.has(p));

/** Right-click: keep a multi-selection when the row is part of it, else select just that row. */
export function contextSelect(sel: Selection, paths: readonly string[], index: number): Selection {
  const path = paths[index];
  if (path === undefined) return sel;
  return sel.selected.has(path) ? { ...sel, cursor: index } : clickSelect(sel, paths, index, { shift: false, ctrl: false });
}
