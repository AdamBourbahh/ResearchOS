import { describe, expect, it } from "vitest";
import type { NbCell } from "../../bindings/NbCell";
import { INITIAL_MODEL, notebookReducer } from "./model";

const CODE_CELL = (id: string, source = "", outputs: Record<string, unknown>[] = []): NbCell => ({
  id, cellType: "code", source, executionCount: null, outputs,
});
const MD_CELL = (id: string, source = ""): NbCell => ({
  id, cellType: "markdown", source, executionCount: null, outputs: [],
});

describe("notebookReducer", () => {
  describe("load", () => {
    it("replaces cells and clears dirty", () => {
      const state = notebookReducer(INITIAL_MODEL, {
        type: "load", mtime: 42,
        cells: [CODE_CELL("a", "print(1)"), MD_CELL("b", "# hi")],
      });
      expect(state.cells).toHaveLength(2);
      expect(state.cells[0]!.source).toBe("print(1)");
      expect(state.dirty).toBe(false);
      expect(state.baseMtime).toBe(42);
    });
  });

  describe("editSource", () => {
    it("marks dirty and updates source", () => {
      const loaded = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [CODE_CELL("x", "old")] });
      const state = notebookReducer(loaded, { type: "editSource", id: "x", source: "new" });
      expect(state.cells[0]!.source).toBe("new");
      expect(state.dirty).toBe(true);
    });
  });

  describe("insertAbove / insertBelow", () => {
    it("inserts a code cell above the target", () => {
      const loaded = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [CODE_CELL("a"), CODE_CELL("b")] });
      const state = notebookReducer(loaded, { type: "insertAbove", id: "b", cellType: "code" });
      expect(state.cells).toHaveLength(3);
      expect(state.cells[1]!.id).not.toBe("a");
      expect(state.cells[1]!.id).not.toBe("b");
      expect(state.cells[2]!.id).toBe("b");
    });

    it("inserts below the target", () => {
      const loaded = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [CODE_CELL("a"), CODE_CELL("b")] });
      const state = notebookReducer(loaded, { type: "insertBelow", id: "a", cellType: "markdown" });
      expect(state.cells).toHaveLength(3);
      expect(state.cells[1]!.cellType).toBe("markdown");
      expect(state.cells[0]!.id).toBe("a");
    });

    it("new cell ids are unique 8-char strings", () => {
      const loaded = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [CODE_CELL("a")] });
      const s1 = notebookReducer(loaded, { type: "insertBelow", id: "a", cellType: "code" });
      const s2 = notebookReducer(s1, { type: "insertBelow", id: "a", cellType: "code" });
      const ids = s2.cells.map((c) => c.id);
      expect(new Set(ids).size).toBe(ids.length);
      expect(ids[1]!.length).toBe(8);
    });
  });

  describe("deleteCell", () => {
    it("removes a cell", () => {
      const loaded = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [CODE_CELL("a"), CODE_CELL("b")] });
      const state = notebookReducer(loaded, { type: "deleteCell", id: "a" });
      expect(state.cells).toHaveLength(1);
      expect(state.cells[0]!.id).toBe("b");
      expect(state.dirty).toBe(true);
    });
  });

  describe("moveUp / moveDown", () => {
    it("swaps with the previous cell", () => {
      const loaded = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [CODE_CELL("a"), CODE_CELL("b"), CODE_CELL("c")] });
      const state = notebookReducer(loaded, { type: "moveUp", id: "b" });
      expect(state.cells.map((c) => c.id)).toEqual(["b", "a", "c"]);
    });

    it("moveUp on first cell is a no-op", () => {
      const loaded = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [CODE_CELL("a"), CODE_CELL("b")] });
      expect(notebookReducer(loaded, { type: "moveUp", id: "a" })).toBe(loaded);
    });

    it("swaps with the next cell", () => {
      const loaded = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [CODE_CELL("a"), CODE_CELL("b"), CODE_CELL("c")] });
      const state = notebookReducer(loaded, { type: "moveDown", id: "b" });
      expect(state.cells.map((c) => c.id)).toEqual(["a", "c", "b"]);
    });

    it("moveDown on last cell is a no-op", () => {
      const loaded = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [CODE_CELL("a"), CODE_CELL("b")] });
      expect(notebookReducer(loaded, { type: "moveDown", id: "b" })).toBe(loaded);
    });
  });

  describe("changeType", () => {
    it("changes type and clears outputs", () => {
      const loaded = notebookReducer(INITIAL_MODEL, {
        type: "load", mtime: 1,
        cells: [{ ...CODE_CELL("a", "x"), executionCount: 3, outputs: [{ output_type: "stream", text: "hi", name: "stdout" }] }],
      });
      const state = notebookReducer(loaded, { type: "changeType", id: "a", cellType: "markdown" });
      expect(state.cells[0]!.cellType).toBe("markdown");
      expect(state.cells[0]!.outputs).toEqual([]);
      expect(state.cells[0]!.executionCount).toBeNull();
    });
  });

  describe("applyEvent – output", () => {
    it("appends output to the matching cell", () => {
      const loaded = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [CODE_CELL("a"), CODE_CELL("b")] });
      const out = { output_type: "stream", name: "stdout", text: "hi\n" };
      const state = notebookReducer(loaded, { type: "applyEvent", event: { type: "output", cell_id: "a", output: out } });
      expect(state.cells[0]!.outputs).toHaveLength(1);
      expect(state.cells[1]!.outputs).toHaveLength(0);
    });

    it("flushes pendingClear on first output", () => {
      let s = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [{ ...CODE_CELL("a"), outputs: [{ output_type: "stream", text: "old", name: "stdout" }] }] });
      s = notebookReducer(s, { type: "applyEvent", event: { type: "clearOutput", cell_id: "a", wait: true } });
      expect(s.cells[0]!.pendingClear).toBe(true);
      expect(s.cells[0]!.outputs).toHaveLength(1); // not cleared yet
      const out = { output_type: "stream", name: "stdout", text: "new\n" };
      s = notebookReducer(s, { type: "applyEvent", event: { type: "output", cell_id: "a", output: out } });
      expect(s.cells[0]!.outputs).toHaveLength(1);
      expect(s.cells[0]!.outputs[0]!["text"]).toBe("new\n");
      expect(s.cells[0]!.pendingClear).toBe(false);
    });
  });

  describe("applyEvent – clearOutput", () => {
    it("wait=false clears immediately", () => {
      let s = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [{ ...CODE_CELL("a"), outputs: [{ output_type: "stream", text: "x", name: "stdout" }] }] });
      s = notebookReducer(s, { type: "applyEvent", event: { type: "clearOutput", cell_id: "a", wait: false } });
      expect(s.cells[0]!.outputs).toHaveLength(0);
    });
  });

  describe("applyEvent – done", () => {
    it("sets execution_count", () => {
      let s = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [CODE_CELL("a")] });
      s = notebookReducer(s, { type: "applyEvent", event: { type: "done", cell_id: "a", execution_count: 7, ok: true } });
      expect(s.cells[0]!.executionCount).toBe(7);
    });
  });

  describe("saved", () => {
    it("clears dirty and updates mtime", () => {
      let s = notebookReducer(INITIAL_MODEL, { type: "load", mtime: 1, cells: [CODE_CELL("a")] });
      s = notebookReducer(s, { type: "editSource", id: "a", source: "x" });
      expect(s.dirty).toBe(true);
      s = notebookReducer(s, { type: "saved", mtime: 99 });
      expect(s.dirty).toBe(false);
      expect(s.baseMtime).toBe(99);
    });
  });
});
