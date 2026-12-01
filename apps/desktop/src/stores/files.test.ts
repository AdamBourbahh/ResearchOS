import { waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FileEntry } from "../bindings/FileEntry";

const ipc = vi.hoisted(() => ({
  filesList: vi.fn(), filesOp: vi.fn(), filesTags: vi.fn(), filesTagsSet: vi.fn(), filesDuplicates: vi.fn(),
}));
vi.mock("../ipc/files", () => ipc);
vi.mock("../ipc/notes", () => ({ noteRead: vi.fn(), notesList: vi.fn() }));

import { useFiles } from "./files";
import { useToasts } from "./toast";

const entry = (path: string, kind: FileEntry["kind"] = "text"): FileEntry => ({ path, name: path.slice(path.lastIndexOf("/") + 1), kind, size: 1, modified: 0, tags: [], children: null });
const toast = () => useToasts.getState().toasts.at(-1);

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.filesList.mockResolvedValue([entry("a.txt")]);
  ipc.filesTags.mockResolvedValue([]);
  useToasts.setState({ toasts: [] });
  useFiles.getState().reset();
});

describe("file operations", () => {
  it("a move offers Undo that runs the inverse move", async () => {
    ipc.filesOp.mockResolvedValueOnce({ paths: ["dest/a.txt"], relinked: [] }).mockResolvedValueOnce({ paths: ["a.txt"], relinked: [] });
    await useFiles.getState().runOp({ type: "move", paths: ["a.txt"], target: "dest" });
    expect(ipc.filesOp).toHaveBeenLastCalledWith({ type: "move", paths: ["a.txt"], target: "dest" });
    expect(toast()?.action?.label).toBe("Undo");
    toast()?.action?.run();
    await waitFor(() => expect(ipc.filesOp).toHaveBeenCalledTimes(2));
    expect(ipc.filesOp).toHaveBeenLastCalledWith({ type: "move", paths: ["dest/a.txt"], target: "" });
    await waitFor(() => expect(toast()?.message).toBe("Undone"));
  });

  it("a rename can be undone with the old name", async () => {
    ipc.filesOp.mockResolvedValue({ paths: ["new.txt"], relinked: [] });
    await useFiles.getState().runOp({ type: "rename", path: "old.txt", name: "new.txt" });
    toast()?.action?.run();
    await waitFor(() => expect(ipc.filesOp).toHaveBeenCalledTimes(2));
    expect(ipc.filesOp).toHaveBeenLastCalledWith({ type: "rename", path: "new.txt", name: "old.txt" });
  });

  it("trashing has no Undo and points at the Recycle Bin", async () => {
    ipc.filesOp.mockResolvedValue({ paths: [], relinked: [] });
    await useFiles.getState().runOp({ type: "trash", paths: ["a.txt"] });
    expect(toast()?.action).toBeUndefined();
    expect(toast()?.message).toContain("Restore from Recycle Bin in Explorer");
  });

  it("reloads the listing and the folder tree after an operation", async () => {
    ipc.filesOp.mockResolvedValue({ paths: ["b"], relinked: [] });
    await useFiles.getState().runOp({ type: "newFolder", parent: null, name: "b" });
    expect(ipc.filesList).toHaveBeenCalledWith({ folder: null, tags: [], kinds: [], showHidden: false });
    expect(ipc.filesTags).toHaveBeenCalled();
  });

  it("reports a failure and keeps working", async () => {
    ipc.filesOp.mockRejectedValue({ code: "conflict", message: "already exists" });
    expect(await useFiles.getState().runOp({ type: "newFolder", parent: null, name: "b" })).toBeNull();
    expect(toast()).toMatchObject({ tone: "error", message: "already exists" });
    expect(useFiles.getState().busy).toBe(false);
  });

  it("reveal selects the file once its folder is listed", async () => {
    ipc.filesList.mockImplementation(async (q: { folder: string | null; kinds: string[] }) => (q.kinds.includes("folder") ? [] : [entry("docs/a.txt"), entry("docs/b.txt")]));
    await useFiles.getState().reveal("docs/b.txt");
    expect(useFiles.getState().folder).toBe("docs");
    expect([...useFiles.getState().sel.selected]).toEqual(["docs/b.txt"]);
    expect(useFiles.getState().sel.cursor).toBe(1);
  });
});
