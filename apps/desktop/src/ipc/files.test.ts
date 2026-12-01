import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

import {
  filesDuplicates, filesList, filesOpenExternal, filesOp, filesPreview, filesReveal, filesTags, filesTagsSet, inboxCapture, inboxDiscard, inboxFileTo, inboxList,
} from "./files";

beforeEach(() => {
  invoke.mockReset().mockResolvedValue(null);
});

describe("files and inbox command wrappers", () => {
  it("send the argument names the Rust commands declare", async () => {
    const query = { folder: "a", tags: ["x"], kinds: ["pdf" as const], showHidden: false };
    await filesList(query);
    await filesPreview("a/b.md");
    await filesOp({ type: "trash", paths: ["a"] });
    await filesTagsSet("a/b.md", ["t"]);
    await filesReveal("a");
    await filesOpenExternal("a/b.pdf");
    await inboxCapture({ type: "text", text: "hi" });
    await inboxFileTo({ item: "i", workspace: "lab", folder: "f", tags: [], name: null });
    await inboxDiscard(["i", "j"]);
    expect(invoke.mock.calls).toEqual([
      ["files_list", { query }],
      ["files_preview", { path: "a/b.md" }],
      ["files_op", { op: { type: "trash", paths: ["a"] } }],
      ["files_tags_set", { path: "a/b.md", tags: ["t"] }],
      ["files_reveal", { path: "a" }],
      ["files_open_external", { path: "a/b.pdf" }],
      ["inbox_capture", { capture: { type: "text", text: "hi" } }],
      ["inbox_file_to", { fileTo: { item: "i", workspace: "lab", folder: "f", tags: [], name: null } }],
      ["inbox_discard", { items: ["i", "j"] }],
    ]);
  });

  it("call argument-less commands without a payload", async () => {
    await filesTags();
    await filesDuplicates();
    await inboxList();
    expect(invoke.mock.calls).toEqual([["files_tags", undefined], ["files_duplicates", undefined], ["inbox_list", undefined]]);
  });

  it("rejects with a normalised IpcError", async () => {
    invoke.mockImplementation(() => Promise.reject({ code: "notFound", message: "gone" }));
    const error = await filesPreview("x").then(() => null, (e: unknown) => e);
    expect(error).toEqual({ code: "notFound", message: "gone" });
  });
});
