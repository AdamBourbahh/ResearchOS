export type SplitDir = "row" | "column";
export interface PaneLeaf { type: "leaf"; id: string; noteId: string | null }
export interface PaneSplit { type: "split"; id: string; dir: SplitDir; a: PaneNode; b: PaneNode }
export type PaneNode = PaneLeaf | PaneSplit;
export interface PaneState { root: PaneNode; focusedId: string; counter: number }

export const MAX_PANES = 4;

export function initialPaneState(): PaneState {
  return { root: { type: "leaf", id: "p1", noteId: null }, focusedId: "p1", counter: 1 };
}

export function leaves(node: PaneNode): PaneLeaf[] {
  return node.type === "leaf" ? [node] : [...leaves(node.a), ...leaves(node.b)];
}

function mapNode(node: PaneNode, f: (n: PaneNode) => PaneNode | null): PaneNode {
  const r = f(node);
  if (r) return r;
  if (node.type === "leaf") return node;
  return { ...node, a: mapNode(node.a, f), b: mapNode(node.b, f) };
}

export function findLeaf(state: PaneState, id: string): PaneLeaf | undefined {
  return leaves(state.root).find((l) => l.id === id);
}

export function focusedLeaf(state: PaneState): PaneLeaf | undefined {
  return findLeaf(state, state.focusedId);
}

/** Split the focused pane; the new pane shows the same note and takes focus. No-op at MAX_PANES. */
export function splitFocused(state: PaneState, dir: SplitDir): PaneState {
  if (leaves(state.root).length >= MAX_PANES) return state;
  const cur = focusedLeaf(state);
  if (!cur) return state;
  const counter = state.counter + 1;
  const fresh: PaneLeaf = { type: "leaf", id: `p${counter}`, noteId: cur.noteId };
  const split: PaneSplit = { type: "split", id: `s${counter}`, dir, a: cur, b: fresh };
  return { root: mapNode(state.root, (n) => (n.id === cur.id ? split : null)), focusedId: fresh.id, counter };
}

function removeLeaf(node: PaneNode, id: string): PaneNode | null {
  if (node.type === "leaf") return node.id === id ? null : node;
  const a = removeLeaf(node.a, id);
  const b = removeLeaf(node.b, id);
  if (!a) return b;
  if (!b) return a;
  return { ...node, a, b };
}

/** Close a pane; its sibling takes the space. The last pane is only emptied. */
export function closePane(state: PaneState, id: string): PaneState {
  const all = leaves(state.root);
  if (!all.some((l) => l.id === id)) return state;
  if (all.length === 1) {
    return { ...state, root: { ...all[0]!, noteId: null } };
  }
  const idx = all.findIndex((l) => l.id === id);
  const root = removeLeaf(state.root, id);
  if (!root) return state;
  if (state.focusedId !== id) return { ...state, root };
  const rest = leaves(root);
  const next = rest[Math.min(idx, rest.length - 1)]!;
  return { ...state, root, focusedId: next.id };
}

export function focusPane(state: PaneState, id: string): PaneState {
  if (id === state.focusedId || !findLeaf(state, id)) return state;
  return { ...state, focusedId: id };
}

export function focusNext(state: PaneState): PaneState {
  const all = leaves(state.root);
  const i = all.findIndex((l) => l.id === state.focusedId);
  const next = all[(i + 1) % all.length];
  return next ? { ...state, focusedId: next.id } : state;
}

export function openNoteInFocused(state: PaneState, noteId: string | null): PaneState {
  return { ...state, root: mapNode(state.root, (n) => (n.id === state.focusedId && n.type === "leaf" ? { ...n, noteId } : null)) };
}