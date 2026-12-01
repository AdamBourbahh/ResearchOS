export type TriageAction = "next" | "prev" | "first" | "last" | "fileTo" | "tag" | "discard" | "toggle" | "all";

export interface TriageKey { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }

/** Keyboard triage of the Inbox list: j/k move, f files, t tags, Delete discards, x toggles. */
export function triageAction(e: TriageKey): TriageAction | null {
  if (e.altKey) return null;
  const mod = e.ctrlKey || e.metaKey;
  if (mod) return e.key.toLowerCase() === "a" && !e.shiftKey ? "all" : null;
  switch (e.key) {
    case "j": case "ArrowDown": return "next";
    case "k": case "ArrowUp": return "prev";
    case "Home": return "first";
    case "End": return "last";
    case "f": case "Enter": return "fileTo";
    case "t": return "tag";
    case "x": case " ": return "toggle";
    case "Delete": return "discard";
    default: return null;
  }
}
