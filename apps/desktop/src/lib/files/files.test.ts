import { describe, expect, it } from "vitest";
import type { FileEntry } from "../../bindings/FileEntry";
import type { FileOp } from "../../bindings/FileOp";
import type { FilePreview } from "../../bindings/FilePreview";
import { enabledFor, menuFor, selectedEntries } from "./menu";
import { canDrop, describeOp, inverseOps, opPaths } from "./ops";
import { breadcrumbs, cleanFolder, noteIdOf, parentOf } from "./path";
import { paperKeyForPdf, previewView } from "./preview";
import {
  clickSelect, contextSelect, EMPTY_SELECTION, edgeSelect, moveSelect, reconcile, selectAll, selectedPaths, toggleCursor,
} from "./selection";
import { normalizeTags, suggestTags } from "./tags";

const entry = (path: string, kind: FileEntry["kind"] = "text", over: Partial<FileEntry> = {}): FileEntry => ({
  path, name: path.slice(path.lastIndexOf("/") + 1), kind, size: 10, modified: 0, tags: [], children: null, ...over,
});
const paths = ["a.md", "b.md", "c.md", "d.md", "e.md"];
const plain = { shift: false, ctrl: false };

describe("selection model", () => {
  it("plain click selects one row and sets the anchor", () => {
    const s = clickSelect(EMPTY_SELECTION, paths, 2, plain);
    expect([...s.selected]).toEqual(["c.md"]);
    expect(s).toMatchObject({ anchor: 2, cursor: 2 });
  });

  it("shift-click selects the range from the anchor in either direction", () => {
    const a = clickSelect(EMPTY_SELECTION, paths, 1, plain);
    expect(selectedPaths(clickSelect(a, paths, 3, { shift: true, ctrl: false }), paths)).toEqual(["b.md", "c.md", "d.md"]);
    expect(selectedPaths(clickSelect(a, paths, 0, { shift: true, ctrl: false }), paths)).toEqual(["a.md", "b.md"]);
  });

  it("ctrl-click toggles a row without losing the others", () => {
    let s = clickSelect(EMPTY_SELECTION, paths, 0, plain);
    s = clickSelect(s, paths, 2, { shift: false, ctrl: true });
    expect(selectedPaths(s, paths)).toEqual(["a.md", "c.md"]);
    s = clickSelect(s, paths, 0, { shift: false, ctrl: true });
    expect(selectedPaths(s, paths)).toEqual(["c.md"]);
  });

  it("arrows move and select, shift extends from the anchor, edges clamp", () => {
    let s = clickSelect(EMPTY_SELECTION, paths, 1, plain);
    s = moveSelect(s, paths, 1, false);
    expect(selectedPaths(s, paths)).toEqual(["c.md"]);
    s = moveSelect(s, paths, 1, true);
    s = moveSelect(s, paths, 1, true);
    expect(selectedPaths(s, paths)).toEqual(["c.md", "d.md", "e.md"]);
    expect(moveSelect(s, paths, 9, false).cursor).toBe(4);
    expect(edgeSelect(s, paths, false, false).cursor).toBe(0);
    expect(moveSelect(EMPTY_SELECTION, [], 1, false)).toBe(EMPTY_SELECTION);
  });

  it("ctrl+space toggles the focused row, ctrl+a selects all", () => {
    const s = toggleCursor(clickSelect(EMPTY_SELECTION, paths, 1, plain), paths);
    expect(selectedPaths(s, paths)).toEqual([]);
    expect(selectedPaths(selectAll(s, paths), paths)).toEqual(paths);
  });

  it("right-click keeps a multi-selection that contains the row, else selects only that row", () => {
    const multi = clickSelect(clickSelect(EMPTY_SELECTION, paths, 0, plain), paths, 2, { shift: true, ctrl: false });
    expect(selectedPaths(contextSelect(multi, paths, 1), paths)).toEqual(["a.md", "b.md", "c.md"]);
    expect(selectedPaths(contextSelect(multi, paths, 4), paths)).toEqual(["e.md"]);
  });

  it("reconcile drops rows that disappeared and clamps the cursor", () => {
    const s = clickSelect(EMPTY_SELECTION, paths, 4, plain);
    const next = reconcile(s, ["a.md", "b.md"]);
    expect(next.selected.size).toBe(0);
    expect(next.cursor).toBe(1);
    expect(reconcile(s, paths)).toBe(s);
  });
});

describe("operation -> undo inverse", () => {
  it("moves back to each original parent with the (possibly renamed) new paths", () => {
    const op: FileOp = { type: "move", paths: ["a/x.md", "b/y.md", "a/z.md"], target: "c" };
    const undo = inverseOps(op, { paths: ["c/x.md", "c/y (2).md", "c/z.md"], relinked: [] });
    expect(undo).toEqual([
      { type: "move", paths: ["c/x.md", "c/z.md"], target: "a" },
      { type: "move", paths: ["c/y (2).md"], target: "b" },
    ]);
  });

  it("moves back to the workspace root as an empty target", () => {
    expect(inverseOps({ type: "move", paths: ["x.md"], target: "d" }, { paths: ["d/x.md"], relinked: [] })).toEqual([{ type: "move", paths: ["d/x.md"], target: "" }]);
  });

  it("rename restores the old name at the new path", () => {
    expect(inverseOps({ type: "rename", path: "docs/old.md", name: "new.md" }, { paths: ["docs/new.md"], relinked: [] }))
      .toEqual([{ type: "rename", path: "docs/new.md", name: "old.md" }]);
  });

  it("copies and new folders are undone by trashing what was created", () => {
    expect(inverseOps({ type: "copy", paths: ["a.md"], target: "b" }, { paths: ["b/a.md"], relinked: [] })).toEqual([{ type: "trash", paths: ["b/a.md"] }]);
    expect(inverseOps({ type: "newFolder", parent: null, name: "x" }, { paths: ["x"], relinked: [] })).toEqual([{ type: "trash", paths: ["x"] }]);
  });

  it("trash has no inverse here and its toast points at the Recycle Bin", () => {
    const op: FileOp = { type: "trash", paths: ["a.md", "b.md"] };
    const result = { paths: [], relinked: [] };
    expect(inverseOps(op, result)).toBeNull();
    expect(describeOp(op, result)).toBe("Moved 2 items to the Recycle Bin. Restore from Recycle Bin in Explorer");
  });

  it("describes relinked notes and aligns op paths", () => {
    expect(describeOp({ type: "move", paths: ["a.md"], target: "" }, { paths: ["a.md"], relinked: ["n1", "n2"] })).toBe("Moved 1 item to Workspace · 2 notes relinked");
    expect(opPaths({ type: "rename", path: "a", name: "b" })).toEqual(["a"]);
    expect(opPaths({ type: "newFolder", parent: null, name: "b" })).toEqual([]);
  });

  it("only allows real moves for drag and drop", () => {
    expect(canDrop(["a/x.md"], "a")).toBe(false);
    expect(canDrop(["a"], "a/b")).toBe(false);
    expect(canDrop(["a"], "a")).toBe(false);
    expect(canDrop(["a/x.md"], "")).toBe(true);
    expect(canDrop([], "a")).toBe(false);
  });
});

describe("paths and tags", () => {
  it("splits and joins workspace paths", () => {
    expect(parentOf("a/b/c.md")).toBe("a/b");
    expect(parentOf("c.md")).toBeNull();
    expect(breadcrumbs("a/b").map((c) => [c.label, c.path])).toEqual([["Workspace", null], ["a", "a"], ["b", "a/b"]]);
    expect(cleanFolder("\\Notes\\ Physics /")).toBe("Notes/Physics");
    expect(noteIdOf("a/b.MD")).toBe("a/b");
  });

  it("normalises and suggests tags", () => {
    expect(normalizeTags(["#Math", " math ", "", "Physics"])).toEqual(["math", "physics"]);
    const known = [{ tag: "physics", count: 3 }, { tag: "math", count: 9 }, { tag: "metaphysics", count: 1 }];
    expect(suggestTags(known, "phy", []).map((t) => t.tag)).toEqual(["physics", "metaphysics"]);
    expect(suggestTags(known, "m", ["math"]).map((t) => t.tag)).toEqual(["metaphysics"]);
  });
});

describe("context menu and toolbar enablement", () => {
  it("offers only New folder on empty space", () => {
    expect(menuFor([]).map((m) => m.id)).toEqual(["newFolder"]);
  });

  it("single file: open, default app, reveal, rename, move, copy, tags, trash", () => {
    expect(menuFor([entry("a.pdf", "pdf")]).map((m) => m.id)).toEqual(["open", "openExternal", "reveal", "rename", "move", "copy", "tags", "trash"]);
    expect(menuFor([entry("n.md", "note")])[0]?.label).toBe("Open as note");
  });

  it("folders have no default-app entry; multi-selection drops rename and open", () => {
    expect(menuFor([entry("d", "folder")]).map((m) => m.id)).not.toContain("openExternal");
    expect(menuFor([entry("a"), entry("b")]).map((m) => m.id)).toEqual(["move", "copy", "tags", "trash"]);
    expect(menuFor([entry("a")]).at(-1)).toMatchObject({ id: "trash", danger: true });
  });

  it("enables toolbar actions from the selection", () => {
    const one = [entry("a")];
    const two = [entry("a"), entry("b")];
    expect(enabledFor("rename", one)).toBe(true);
    expect(enabledFor("rename", two)).toBe(false);
    expect(enabledFor("trash", [])).toBe(false);
    expect(enabledFor("trash", two)).toBe(true);
    expect(enabledFor("newFolder", [])).toBe(true);
    expect(enabledFor("openExternal", [entry("d", "folder")])).toBe(false);
  });

  it("selected entries keep list order", () => {
    const list = [entry("a"), entry("b"), entry("c")];
    const sel = { anchor: 0, cursor: 0, selected: new Set(["c", "a"]) };
    expect(selectedEntries(list, sel).map((e) => e.path)).toEqual(["a", "c"]);
  });
});

describe("preview view selection", () => {
  const view = (kind: FileEntry["kind"], path: string, preview: FilePreview) => previewView(entry(path, kind), preview);

  it("text and code render monospace text, notes offer to open as a note", () => {
    expect(view("code", "x.rs", { type: "text", text: "fn main() {}", truncated: false, language: "rust" })).toMatchObject({ view: "text", language: "rust", asNote: null, extracted: false });
    expect(view("note", "a/b.md", { type: "text", text: "# hi", truncated: true, language: "markdown" })).toMatchObject({ view: "text", asNote: "a/b", truncated: true });
  });

  it("office documents show extracted text", () => {
    expect(view("office", "r.docx", { type: "text", text: "body", truncated: false, language: null })).toMatchObject({ view: "text", extracted: true });
  });

  it("images, pdf and csv map to their viewers", () => {
    expect(view("image", "img/a b.png", { type: "image", path: "img/a b.png", width: 4, height: 3 })).toEqual({ view: "image", url: "wsfile://localhost/img%2Fa%20b.png", width: 4, height: 3 });
    expect(view("pdf", "library/pdf/smith24.pdf", { type: "pdf", path: "library/pdf/smith24.pdf", pages: 12 })).toEqual({ view: "pdf", path: "library/pdf/smith24.pdf", pages: 12, paperKey: "smith24" });
    expect(view("pdf", "scans/a.pdf", { type: "pdf", path: "scans/a.pdf", pages: null })).toMatchObject({ view: "pdf", paperKey: null });
    expect(view("csv", "d.csv", { type: "csv", path: "d.csv" })).toEqual({ view: "csv", path: "d.csv" });
    expect(paperKeyForPdf("x/y.pdf")).toBeNull();
  });

  it("media stream from the file protocol, archives list entries, binaries show hex", () => {
    expect(view("video", "talk.mp4", { type: "media", path: "talk.mp4", mime: "video/mp4", video: true })).toEqual({ view: "media", url: "wsfile://localhost/talk.mp4", mime: "video/mp4", video: true });
    const entries = [{ name: "a.txt", size: 3, directory: false }];
    expect(view("archive", "a.zip", { type: "archive", entries, total: 9 })).toEqual({ view: "archive", entries, total: 9 });
    expect(view("other", "x.bin", { type: "hex", text: "00000000  de ad", truncated: true })).toEqual({ view: "hex", text: "00000000  de ad", truncated: true });
  });

  it("too large and unsupported fall back to metadata with Open externally", () => {
    expect(view("other", "big.bin", { type: "tooLarge", kilobytes: 3072 })).toMatchObject({ view: "meta", reason: "tooLarge", detail: "big.bin is 3.0 MiB, too large to preview" });
    expect(view("archive", "a.zip", { type: "unsupported", kind: "archive" })).toMatchObject({ view: "meta", reason: "unsupported" });
  });
});
