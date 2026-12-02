import { describe, expect, it, vi } from "vitest";
import type { FileEntry } from "../../bindings/FileEntry";
import type { InboxItem } from "../../bindings/InboxItem";
import { classifyCapture, captureLabel } from "./capture";
import { installDropRouting, routeDropEvent, type DropEvent, type DropRouter, type Listen } from "./dragDrop";
import { buildFileTo, readRecentFolders, rememberFolder } from "./fileTo";
import { rankFolders, splitFolderInput } from "./suggest";
import { triageAction } from "./triage";
import { isInboxWorkspace, withoutInbox } from "./workspace";

const item = (over: Partial<InboxItem> = {}): InboxItem => ({ path: "scan 1.pdf", name: "scan 1.pdf", kind: "pdf", source: "file", added: 1, tags: [], summary: null, ...over });
const folder = (path: string): FileEntry => ({ path, name: path.slice(path.lastIndexOf("/") + 1), kind: "folder", size: 0, modified: 0, tags: [], children: 0 });

describe("drag-drop routing", () => {
  const router = () => ({ setActive: vi.fn<DropRouter["setActive"]>(), capture: vi.fn<DropRouter["capture"]>() });

  it("shows the overlay while files hover and hides it on leave", () => {
    const r = router();
    routeDropEvent({ type: "enter", paths: ["C:\\a.pdf"] }, r);
    routeDropEvent({ type: "over" }, r);
    routeDropEvent({ type: "leave" }, r);
    expect(r.setActive.mock.calls).toEqual([[true], [false]]);
    expect(r.capture).not.toHaveBeenCalled();
  });

  it("a drop becomes one files capture with the absolute paths", () => {
    const r = router();
    routeDropEvent({ type: "drop", paths: ["C:\\a.pdf", "C:\\b\\c.csv"] }, r);
    expect(r.setActive).toHaveBeenCalledWith(false);
    expect(r.capture).toHaveBeenCalledWith({ type: "files", paths: ["C:\\a.pdf", "C:\\b\\c.csv"] });
  });

  it("an empty drop captures nothing", () => {
    const r = router();
    routeDropEvent({ type: "drop", paths: [] }, r);
    routeDropEvent({ type: "enter", paths: [] }, r);
    expect(r.capture).not.toHaveBeenCalled();
    expect(r.setActive).toHaveBeenLastCalledWith(false);
  });

  it("listens through the Tauri event and cleans up, even when the listener resolves late", async () => {
    const r = router();
    const off = vi.fn();
    let emit: (e: DropEvent) => void = () => undefined;
    let resolve: (fn: () => void) => void = () => undefined;
    const listen: Listen = (handler) => new Promise((res) => {
      emit = (payload) => handler({ payload });
      resolve = res;
    });
    const stop = installDropRouting(r, listen);
    resolve(off);
    await Promise.resolve();
    emit({ type: "drop", paths: ["C:\\x.txt"] });
    expect(r.capture).toHaveBeenCalledWith({ type: "files", paths: ["C:\\x.txt"] });
    stop();
    expect(off).toHaveBeenCalledTimes(1);

    const late = vi.fn();
    let lateResolve: (fn: () => void) => void = () => undefined;
    const stopEarly = installDropRouting(r, () => new Promise((res) => { lateResolve = res; }));
    stopEarly();
    lateResolve(late);
    await Promise.resolve();
    expect(late).toHaveBeenCalledTimes(1);
  });

  it("survives a window without Tauri", async () => {
    const stop = installDropRouting(router(), () => Promise.reject(new Error("no tauri")));
    await Promise.resolve();
    expect(() => stop()).not.toThrow();
  });
});

describe("capture classification", () => {
  it("detects links and text, ignores blanks", () => {
    expect(classifyCapture("  https://arxiv.org/abs/1706.03762 ")).toEqual({ type: "link", url: "https://arxiv.org/abs/1706.03762", title: null });
    expect(classifyCapture("www.example.com/x")).toEqual({ type: "link", url: "https://www.example.com/x", title: null });
    expect(classifyCapture("read https://x.org later")).toEqual({ type: "text", text: "read https://x.org later" });
    expect(classifyCapture("   ")).toBeNull();
    expect(captureLabel(classifyCapture("http://a.b"))).toBe("Link");
    expect(captureLabel(classifyCapture("note"))).toBe("Text");
  });
});

describe("File to payload", () => {
  it("cleans the folder, merges and normalises tags, keeps the name unless changed", () => {
    const payload = buildFileTo(item({ tags: ["Scan"] }), { workspace: "lab", folder: "\\Papers\\ 2026/", tags: ["#Physics", "scan"], name: "" });
    expect(payload).toEqual({ item: "scan 1.pdf", workspace: "lab", folder: "Papers/2026", tags: ["scan", "physics"], name: null });
    expect(buildFileTo(item(), { workspace: "lab", folder: "", tags: [], name: "scan 1.pdf" }).name).toBeNull();
    expect(buildFileTo(item(), { workspace: "lab", folder: "", tags: [], name: " thesis.pdf " }).name).toBe("thesis.pdf");
  });

  it("remembers recent folders per workspace, newest first, capped", () => {
    const store = new Map<string, string>();
    const storage = { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v) };
    for (const f of ["a", "b", "c", "d", "e", "f", "g", "b"]) rememberFolder("lab", f, storage);
    rememberFolder("lab", "", storage);
    rememberFolder("other", "z", storage);
    expect(readRecentFolders("lab", storage)).toEqual(["b", "g", "f", "e", "d", "c"]);
    expect(readRecentFolders("other", storage)).toEqual(["z"]);
    expect(readRecentFolders("none", storage)).toEqual([]);
  });

  it("suggests folders from the listing, then recents", () => {
    expect(splitFolderInput("Notes/Ph")).toEqual({ parent: "Notes", prefix: "ph" });
    expect(splitFolderInput("Notes/")).toEqual({ parent: "Notes", prefix: "" });
    expect(splitFolderInput("x")).toEqual({ parent: "", prefix: "x" });
    const listed = [folder("Notes/Physics"), folder("Notes/Maths"), folder("Notes/Metaphysics")];
    expect(rankFolders("Notes/ph", listed, ["Papers"])).toEqual(["Notes/Physics", "Notes/Metaphysics"]);
    expect(rankFolders("", [folder("Papers"), folder("Notes")], ["Notes/Physics", "Papers"])).toEqual(["Notes/Physics", "Papers", "Notes"]);
    expect(rankFolders("Notes/Physics", [folder("Notes/Physics")], [])).toEqual([]);
    expect(rankFolders("zzz", null, ["Papers"])).toEqual([]);
  });
});

describe("triage keys", () => {
  const k = (key: string, over: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }> = {}) => triageAction({ key, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...over });
  it("maps j/k, f, t, Delete and select-all", () => {
    expect([k("j"), k("k"), k("f"), k("Enter"), k("t"), k("Delete"), k("x"), k("Home"), k("End")]).toEqual(["next", "prev", "fileTo", "fileTo", "tag", "discard", "toggle", "first", "last"]);
    expect(k("a", { ctrlKey: true })).toBe("all");
    expect(k("j", { ctrlKey: true })).toBeNull();
    expect(k("z")).toBeNull();
  });
});

describe("Inbox workspace filtering", () => {
  it("hides only the global Inbox", () => {
    const base = { id: "x", root: "C:/x", subject: null, lastOpened: 0, available: true };
    const list = [{ ...base, name: "Inbox", kind: "general" as const }, { ...base, id: "lab", name: "Lab", kind: "research" as const }, { ...base, id: "i2", name: "Inbox", kind: "project" as const }];
    expect(withoutInbox(list).map((w) => w.id)).toEqual(["lab", "i2"]);
    expect(isInboxWorkspace(list[0] as never)).toBe(true);
  });
});
