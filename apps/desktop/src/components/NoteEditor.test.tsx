import { act, render, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { NoteContent } from "../bindings/NoteContent";

const noteRead = vi.hoisted(() => vi.fn());
const noteWrite = vi.hoisted(() => vi.fn());
vi.mock("../ipc/notes", () => ({ noteRead, noteWrite, notesList: vi.fn(), noteResolve: vi.fn(), noteCreate: vi.fn() }));
vi.mock("../ipc/links", () => ({ completeLinks: vi.fn().mockResolvedValue([]), linksBacklinks: vi.fn(), linksUnlinked: vi.fn() }));
vi.mock("../ipc/workspace", () => ({
  pickFolder: vi.fn(), workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceCreate: vi.fn(),
  workspaceOpen: vi.fn(), workspaceForget: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(),
  commandsRegister: vi.fn(), appReady: vi.fn(),
}));

import { EditorView } from "@codemirror/view";
import { ATTENTION } from "../editor/fixtures";
import { emitApp } from "../lib/bus";
import { useDocStatus } from "../stores/docStatus";
import NoteEditor from "./NoteEditor";

const NOTE: NoteContent = { id: "n", title: "N", path: "n.md", text: "# Hello\n\nsee [[Other]] and $x^2$", mtime: 1 };
const text = (c: HTMLElement) => c.querySelector(".cm-content")?.textContent ?? "";

describe("NoteEditor", () => {
  beforeEach(() => {
    noteRead.mockReset().mockResolvedValue(NOTE);
    noteWrite.mockReset();
    useDocStatus.setState({ byLeaf: {} });
  });

  it("mounts the note text with styled link tokens and reports a clean status", async () => {
    const { container } = render(<NoteEditor leafId="p1" content={NOTE} />);
    await waitFor(() => expect(container.querySelector(".cm-wikilink")?.textContent).toBe("[[Other]]"));
    expect(text(container)).toContain("# Hello");
    expect(useDocStatus.getState().byLeaf.p1).toBe("clean");
  });

  it("replaces the text when the file changes on disk and the editor is clean", async () => {
    const { container } = render(<NoteEditor leafId="p1" content={NOTE} />);
    await waitFor(() => expect(text(container)).toContain("Hello"));
    noteRead.mockResolvedValue({ ...NOTE, text: "# Hello there\n\nsee [[Other]] and $x^2$", mtime: 2 });
    await act(async () => emitApp({ type: "index", paths: ["n.md"] }));
    await waitFor(() => expect(text(container)).toContain("Hello there"));
    expect(noteWrite).not.toHaveBeenCalled();
    expect(useDocStatus.getState().byLeaf.p1).toBe("clean");
  });

  it("ignores index events for other files", async () => {
    const { container } = render(<NoteEditor leafId="p1" content={NOTE} />);
    await waitFor(() => expect(text(container)).toContain("Hello"));
    noteRead.mockClear();
    await act(async () => emitApp({ type: "index", paths: ["other.md"] }));
    expect(noteRead).not.toHaveBeenCalled();
  });

  describe("what reaches the disk", () => {
    const viewOf = (c: HTMLElement) => EditorView.findFromDOM(c.querySelector<HTMLElement>(".cm-editor")!)!;
    const lastWrite = () => (noteWrite.mock.calls.at(-1)?.[0] as { text: string }).text;
    const open = async (text: string) => {
      const note = { ...NOTE, text };
      noteRead.mockResolvedValue(note);
      const r = render(<NoteEditor leafId="p1" content={note} />);
      await waitFor(() => expect(r.container.querySelector(".cm-editor")).not.toBeNull());
      return { ...r, view: viewOf(r.container), note };
    };
    beforeEach(() => noteWrite.mockImplementation(async () => ({ id: "n", title: "N", mtime: 2 })));

    it("saves math + frontmatter notes byte-identical except for the typed text", async () => {
      const { view } = await open(ATTENTION);
      let expected = ATTENTION;
      for (const typed of ["\nAutosave probe line.", "\n[[trans", "\n[@vas"]) {
        view.dispatch({ changes: { from: view.state.doc.length, insert: typed } });
        expected += typed;
      }
      await waitFor(() => expect(lastWrite()).toBe(expected), { timeout: 3000 });
    });

    it("writes exactly the original text after an edit that was undone", async () => {
      const { view } = await open(ATTENTION);
      view.dispatch({ changes: { from: 0, insert: "x" } });
      view.dispatch({ changes: { from: 0, to: 1 } });
      await waitFor(() => expect(noteWrite).toHaveBeenCalled(), { timeout: 3000 });
      expect(lastWrite()).toBe(ATTENTION);
    });

    it("preserves CRLF line endings on save", async () => {
      const crlf = ATTENTION.replace(/\n/g, "\r\n");
      const { view } = await open(crlf);
      view.dispatch({ changes: { from: view.state.doc.length, insert: "\nmore" } });
      await waitFor(() => expect(noteWrite).toHaveBeenCalled(), { timeout: 3000 });
      expect(lastWrite()).toBe(`${crlf}\r\nmore`);
    });

    it("our own save echoed back as an index event does not touch the document or write again", async () => {
      const { view } = await open(ATTENTION);
      view.dispatch({ changes: { from: view.state.doc.length, insert: "\nmore" } });
      await waitFor(() => expect(noteWrite).toHaveBeenCalledTimes(1), { timeout: 3000 });
      for (const mtime of [2, 3]) {
        noteRead.mockResolvedValue({ ...NOTE, text: `${ATTENTION}\nmore`, mtime });
        await act(async () => emitApp({ type: "index", paths: ["n.md"] }));
      }
      await new Promise((r) => setTimeout(r, 50));
      expect(view.state.doc.toString()).toBe(`${ATTENTION}\nmore`);
      expect(noteWrite).toHaveBeenCalledTimes(1);
    });
  });
});
