import type { ContextChip } from "../bindings/ContextChip";
import { focusedLeaf, type PaneState } from "./paneTree";

/** What the focused pane is showing, as a pinnable chip (null when nothing is pinnable). */
export function currentChip(state: PaneState & { contents: Record<string, { title: string } | undefined> }): ContextChip | null {
  const c = focusedLeaf(state)?.content;
  if (!c) return null;
  switch (c.kind) {
    case "note":
      return { target: { type: "note", id: c.id }, label: state.contents[c.id]?.title ?? c.id, estTokens: 0 };
    case "lab":
      if (!c.selected) return null;
      return c.tab === "runs"
        ? { target: { type: "run", id: c.selected }, label: c.selected, estTokens: 0 }
        : { target: { type: "hypothesis", id: c.selected }, label: c.selected, estTokens: 0 };
    case "literature": {
      const v = c.view;
      if (v.type === "paper") {
        return v.highlight
          ? { target: { type: "highlight", key: v.key, page: v.page ?? 1, highlight: v.highlight }, label: `${v.key} highlight`, estTokens: 0 }
          : { target: { type: "paper", key: v.key }, label: v.key, estTokens: 0 };
      }
      if (v.type === "sota" && v.id) return { target: { type: "sota", matrix: v.id }, label: v.id, estTokens: 0 };
      return null;
    }
    default:
      return null;
  }
}
