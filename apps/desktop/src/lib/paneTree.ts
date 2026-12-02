import type { FileKind } from "../bindings/FileKind";
import type { GraphScope } from "../bindings/GraphScope";

export type SplitDir = "row" | "column";
export type LiteratureView =
  | { type: "library"; importing?: boolean }
  | { type: "paper"; key: string; page?: number; highlight?: string }
  | { type: "sota"; id?: string; row?: string; column?: string }
  | { type: "citations"; paper?: string };
/** The Agent tools pane has one view (the MCP server); kept as a tab for pane-state shape. */
export type AgentTab = "mcp";
export type StudyTab = "Review" | "Concepts" | "Export";
export type DataTab = "CSV sheet" | "Note views";
/** Planner and settings areas: one pane per kind, no parameters. */
export type PlannerKind = "today" | "tasks" | "schedule" | "focus" | "grades" | "subjects" | "settings" | "files" | "inbox";
export const PLANNER_KINDS: readonly PlannerKind[] = ["today", "tasks", "schedule", "focus", "grades", "subjects", "settings", "files", "inbox"];
export type PaneContent =
  | { kind: PlannerKind }
  | { kind: "note"; id: string }
  | { kind: "graph"; scope: GraphScope }
  | { kind: "lab"; tab: "runs" | "hypotheses"; selected: string | null }
  | { kind: "literature"; view: LiteratureView }
  | { kind: "agent"; tab: AgentTab }
  | { kind: "study"; tab: StudyTab }
  | { kind: "data"; tab: DataTab }
  /** A CLI agent terminal; `templateId` null shows the template chooser. */
  | { kind: "cli"; templateId: string | null }
  /** Any non-note workspace file (image, PDF, media, archive, text...) in the file viewer. */
  | { kind: "file"; path: string; fileKind: FileKind; page?: number };
export interface PaneLeaf {
  type: "leaf";
  id: string;
  content: PaneContent | null;
  /** Earlier destinations of this pane, most recent last (see `goBack`). */
  back?: PaneContent[];
}

/** Destinations kept per pane. */
export const BACK_LIMIT = 20;

/** Whether two contents are the same destination (view details such as a graph's depth or
 * the import form being open do not count). */
export function sameDestination(a: PaneContent, b: PaneContent): boolean {
  if (a.kind !== b.kind) return false;
  switch (a.kind) {
    case "note": return a.id === (b as typeof a).id;
    case "file": return a.path === (b as typeof a).path;
    case "literature": {
      const v = a.view;
      const w = (b as typeof a).view;
      if (v.type !== w.type) return false;
      return v.type === "paper" ? v.key === (w as typeof v).key : v.type === "sota" ? v.id === (w as typeof v).id : true;
    }
    default: return true;
  }
}
export interface PaneSplit { type: "split"; id: string; dir: SplitDir; a: PaneNode; b: PaneNode }
export type PaneNode = PaneLeaf | PaneSplit;
export interface PaneState {
  root: PaneNode;
  focusedId: string;
  counter: number;
  /** Note of the most recently focused note pane; local graphs follow it. */
  lastNoteId: string | null;
}

export const MAX_PANES = 4;

export function initialPaneState(): PaneState {
  return { root: { type: "leaf", id: "p1", content: null }, focusedId: "p1", counter: 1, lastNoteId: null };
}

export function leaves(node: PaneNode): PaneLeaf[] {
  return node.type === "leaf" ? [node] : [...leaves(node.a), ...leaves(node.b)];
}

/** Note id shown by a leaf, or null for empty/graph panes. */
export function noteIdOf(leaf: PaneLeaf | undefined): string | null {
  return leaf?.content?.kind === "note" ? leaf.content.id : null;
}

function mapNode(node: PaneNode, f: (n: PaneNode) => PaneNode | null): PaneNode {
  const r = f(node);
  if (r) return r;
  if (node.type === "leaf") return node;
  return { ...node, a: mapNode(node.a, f), b: mapNode(node.b, f) };
}

export function remapNotePanes(state: PaneState, remap: (id: string) => string | null): PaneState {
  const root = mapNode(state.root, (node) => {
    if (node.type !== "leaf" || !node.content) return null;
    const content = node.content;
    if (content.kind === "note") {
      const id = remap(content.id);
      if (id !== content.id) return { ...node, content: id ? { kind: "note", id } : null };
    } else if (content.kind === "graph" && content.scope.type === "local") {
      const note = remap(content.scope.note);
      if (note !== content.scope.note) {
        return { ...node, content: { kind: "graph", scope: note ? { ...content.scope, note } : { type: "global" } } };
      }
    }
    return null;
  });
  return { ...state, root, lastNoteId: state.lastNoteId ? remap(state.lastNoteId) : null };
}

export function findLeaf(state: PaneState, id: string): PaneLeaf | undefined {
  return leaves(state.root).find((l) => l.id === id);
}

export function focusedLeaf(state: PaneState): PaneLeaf | undefined {
  return findLeaf(state, state.focusedId);
}

/** Keep `lastNoteId` in sync with whatever the focused pane shows. */
function track(state: PaneState): PaneState {
  const id = noteIdOf(focusedLeaf(state));
  return id && id !== state.lastNoteId ? { ...state, lastNoteId: id } : state;
}

/** Split the focused pane; the new pane shows the same content and takes focus. No-op at MAX_PANES. */
export function splitFocused(state: PaneState, dir: SplitDir): PaneState {
  if (leaves(state.root).length >= MAX_PANES) return state;
  const cur = focusedLeaf(state);
  if (!cur) return state;
  const counter = state.counter + 1;
  const fresh: PaneLeaf = { type: "leaf", id: `p${counter}`, content: cur.content };
  const split: PaneSplit = { type: "split", id: `s${counter}`, dir, a: cur, b: fresh };
  return track({ ...state, root: mapNode(state.root, (n) => (n.id === cur.id ? split : null)), focusedId: fresh.id, counter });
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
    return { ...state, root: { ...all[0]!, content: null } };
  }
  const idx = all.findIndex((l) => l.id === id);
  const root = removeLeaf(state.root, id);
  if (!root) return state;
  if (state.focusedId !== id) return { ...state, root };
  const rest = leaves(root);
  const next = rest[Math.min(idx, rest.length - 1)]!;
  return track({ ...state, root, focusedId: next.id });
}

export function focusPane(state: PaneState, id: string): PaneState {
  if (id === state.focusedId || !findLeaf(state, id)) return state;
  return track({ ...state, focusedId: id });
}

export function focusNext(state: PaneState): PaneState {
  const all = leaves(state.root);
  const i = all.findIndex((l) => l.id === state.focusedId);
  const next = all[(i + 1) % all.length];
  return next ? track({ ...state, focusedId: next.id }) : state;
}

/** Show `content` in a leaf; the previous destination goes onto the leaf's back stack. */
function setContent(state: PaneState, leafId: string, content: PaneContent | null): PaneState {
  return {
    ...state,
    root: mapNode(state.root, (n) => {
      if (n.id !== leafId || n.type !== "leaf") return null;
      const prev = n.content;
      const moved = prev !== null && content !== null && !sameDestination(prev, content);
      const back = moved ? [...(n.back ?? []), prev].slice(-BACK_LIMIT) : n.back;
      return back ? { ...n, content, back } : { ...n, content };
    }),
  };
}

/** Replace a leaf's content in place, keeping its history (view refinements). */
function refineContent(state: PaneState, leafId: string, content: PaneContent): PaneState {
  return { ...state, root: mapNode(state.root, (n) => (n.id === leafId && n.type === "leaf" ? { ...n, content } : null)) };
}

/** Return a pane to its previous destination; no-op when it has none. */
export function goBack(state: PaneState, leafId: string): PaneState {
  const leaf = findLeaf(state, leafId);
  const prev = leaf?.back?.at(-1);
  if (!leaf || !prev) return state;
  const back = leaf.back!.slice(0, -1);
  return track({
    ...state,
    root: mapNode(state.root, (n) => (n.id === leafId && n.type === "leaf" ? { ...n, content: prev, back } : null)),
    focusedId: leafId,
  });
}

export function openLiterature(state: PaneState, view: LiteratureView): PaneState {
  const existing = leaves(state.root).find((leaf) => leaf.content?.kind === "literature");
  const current = focusedLeaf(state);
  if (existing || !current || !current.content || leaves(state.root).length >= MAX_PANES || current.content.kind !== "note") {
    const target = existing?.id ?? state.focusedId;
    return { ...setContent(state, target, { kind: "literature", view }), focusedId: target };
  }
  const split = splitFocused(state, "row");
  return refineContent(split, split.focusedId, { kind: "literature", view });
}

export function openLab(state: PaneState, tab: "runs" | "hypotheses", selected: string | null = null): PaneState {
  const existing = leaves(state.root).find((l) => l.content?.kind === "lab");
  const id = existing?.id ?? state.focusedId;
  return { ...setContent(state,id,{ kind:"lab",tab,selected }), focusedId:id };
}

/** Reuse the agent hub pane if one exists, else show it beside the focused content. */
export function openAgent(state: PaneState, tab: AgentTab): PaneState {
  const existing = leaves(state.root).find((l) => l.content?.kind === "agent");
  if (existing) return { ...setContent(state, existing.id, { kind: "agent", tab }), focusedId: existing.id };
  return openBeside(state, { kind: "agent", tab });
}

export function openCli(state: PaneState, templateId: string | null): PaneState {
  const existing = leaves(state.root).find((l) => l.content?.kind === "cli");
  if (existing) return { ...setContent(state, existing.id, { kind: "cli", templateId }), focusedId: existing.id };
  return openBeside(state, { kind: "cli", templateId });
}

/** Reuse the file viewer pane if one exists, else show the file beside the focused content. */
export function openFile(state: PaneState, path: string, fileKind: FileKind, page?: number): PaneState {
  const content: PaneContent = page ? { kind: "file", path, fileKind, page } : { kind: "file", path, fileKind };
  const existing = leaves(state.root).find((l) => l.content?.kind === "file");
  if (existing) return { ...setContent(state, existing.id, content), focusedId: existing.id };
  return openBeside(state, content);
}

export function openStudy(state: PaneState, tab: StudyTab): PaneState {
  const existing = leaves(state.root).find((l) => l.content?.kind === "study");
  if (existing) return { ...setContent(state, existing.id, { kind: "study", tab }), focusedId: existing.id };
  return openBeside(state, { kind: "study", tab });
}

export function openData(state: PaneState, tab: DataTab): PaneState {
  const existing = leaves(state.root).find((leaf) => leaf.content?.kind === "data");
  if (existing) return { ...setContent(state, existing.id, { kind: "data", tab }), focusedId: existing.id };
  return openBeside(state, { kind: "data", tab });
}

/** Focus the pane already showing a planner area, else open it beside the focused content. */
export function openPlanner(state: PaneState, kind: PlannerKind): PaneState {
  const existing = leaves(state.root).find((l) => l.content?.kind === kind);
  if (existing) return track({ ...state, focusedId: existing.id });
  return openBeside(state, { kind });
}

/** Show `content` in a new pane beside a non-empty focused pane, else in the focused pane itself. */
function openBeside(state: PaneState, content: PaneContent): PaneState {
  const cur = focusedLeaf(state);
  if (!cur || cur.content === null || leaves(state.root).length >= MAX_PANES) {
    return track(setContent(state, state.focusedId, content));
  }
  const split = splitFocused(state, "row");
  return track(refineContent(split, split.focusedId, content));
}

export function openNoteInFocused(state: PaneState, noteId: string | null): PaneState {
  return track(setContent(state, state.focusedId, noteId === null ? null : { kind: "note", id: noteId }));
}

/**
 * Open a note from a pane that must stay visible (the graph): in another pane when one exists,
 * otherwise in `fromLeafId` itself. The target pane takes focus.
 */
export function openNoteBeside(state: PaneState, noteId: string, fromLeafId: string): PaneState {
  const all = leaves(state.root);
  const target = all.find((l) => l.id !== fromLeafId && l.content?.kind !== "graph") ?? all.find((l) => l.id !== fromLeafId) ?? all.find((l) => l.id === fromLeafId);
  if (!target) return state;
  return track({ ...setContent(state, target.id, { kind: "note", id: noteId }), focusedId: target.id });
}

/** Replace the scope of a graph pane (depth change, follow-the-note). */
export function setGraphScope(state: PaneState, leafId: string, scope: GraphScope): PaneState {
  const leaf = findLeaf(state, leafId);
  if (leaf?.content?.kind !== "graph") return state;
  return refineContent(state, leafId, { kind: "graph", scope });
}

/**
 * Show a graph: reuse an existing graph pane, else split off a new one beside the focused pane,
 * else (at MAX_PANES) take over the focused pane.
 */
export function openGraph(state: PaneState, scope: GraphScope): PaneState {
  const existing = leaves(state.root).find((l) => l.content?.kind === "graph");
  if (existing) return track({ ...setContent(state, existing.id, { kind: "graph", scope }), focusedId: existing.id });
  const cur = focusedLeaf(state);
  if (!cur) return state;
  if (cur.content === null || leaves(state.root).length >= MAX_PANES) {
    return track(setContent(state, cur.id, { kind: "graph", scope }));
  }
  const counter = state.counter + 1;
  const fresh: PaneLeaf = { type: "leaf", id: `p${counter}`, content: { kind: "graph", scope } };
  const split: PaneSplit = { type: "split", id: `s${counter}`, dir: "row", a: cur, b: fresh };
  return track({ ...state, root: mapNode(state.root, (n) => (n.id === cur.id ? split : null)), focusedId: fresh.id, counter });
}
