import type { FileOp } from "../../bindings/FileOp";
import type { FileOpResult } from "../../bindings/FileOpResult";
import { nameOf, parentOf } from "./path";

/**
 * Operations that undo `op` given what Rust reported. Run in order. `null` = not undoable here
 * (trash is restored from the OS Recycle Bin).
 */
export function inverseOps(op: FileOp, result: FileOpResult): FileOp[] | null {
  switch (op.type) {
    case "move": {
      // One inverse move per original parent folder, restoring the (possibly auto-renamed) entries.
      const byParent = new Map<string, string[]>();
      op.paths.forEach((from, i) => {
        const now = result.paths[i];
        if (now === undefined) return;
        const key = parentOf(from) ?? "";
        byParent.set(key, [...(byParent.get(key) ?? []), now]);
      });
      const ops = [...byParent].map(([parent, paths]): FileOp => ({ type: "move", paths, target: parent }));
      return ops.length ? ops : null;
    }
    case "rename": {
      const now = result.paths[0];
      return now === undefined ? null : [{ type: "rename", path: now, name: nameOf(op.path) }];
    }
    case "copy":
    case "newFolder":
      return result.paths.length ? [{ type: "trash", paths: result.paths }] : null;
    case "trash":
      return null;
  }
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** Toast text for a finished operation. */
export function describeOp(op: FileOp, result: FileOpResult): string {
  const links = result.relinked.length ? ` · ${plural(result.relinked.length, "note", "notes")} relinked` : "";
  switch (op.type) {
    case "move": return `Moved ${plural(op.paths.length, "item", "items")} to ${op.target || "Workspace"}${links}`;
    case "copy": return `Copied ${plural(op.paths.length, "item", "items")} to ${op.target || "Workspace"}`;
    case "rename": return `Renamed to ${nameOf(result.paths[0] ?? op.name)}${links}`;
    case "newFolder": return `Created folder ${nameOf(result.paths[0] ?? op.name)}`;
    case "trash": return `Moved ${plural(op.paths.length, "item", "items")} to the Recycle Bin. Restore from Recycle Bin in Explorer`;
  }
}

/** Paths an operation acts on, in order (aligned with `FileOpResult.paths` for move/copy/rename). */
export const opPaths = (op: FileOp): string[] => (op.type === "rename" ? [op.path] : op.type === "newFolder" ? [] : op.paths);

/** Dropping `paths` onto folder `target` ("" = root) is a real, legal move. */
export function canDrop(paths: readonly string[], target: string): boolean {
  if (!paths.length) return false;
  if (paths.some((p) => target === p || target.startsWith(`${p}/`))) return false; // into itself or a descendant
  return paths.some((p) => (parentOf(p) ?? "") !== target); // at least one entry actually changes folder
}
