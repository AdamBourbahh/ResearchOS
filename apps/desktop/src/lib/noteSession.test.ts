import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { NoteContent } from "../bindings/NoteContent";
import type { NoteSaved } from "../bindings/NoteSaved";
import {
  AUTOSAVE_MS, initialDoc, NoteSession, reduceDoc, type DocEvent, type DocState, type SessionHooks,
} from "./noteSession";

const run = (s: DocState, ...events: DocEvent[]) => {
  let state = s;
  let effect: ReturnType<typeof reduceDoc>["effect"] = null;
  for (const e of events) ({ state, effect } = reduceDoc(state, e));
  return { state, effect };
};

describe("reduceDoc", () => {
  it("edit -> dirty; save -> saving -> clean", () => {
    const { state } = run(initialDoc(1), { type: "edit" }, { type: "saveStarted" }, { type: "saved", mtime: 2 });
    expect(state).toMatchObject({ status: "clean", mtime: 2 });
  });

  it("edits during a save leave the note dirty afterwards", () => {
    const { state } = run(initialDoc(1), { type: "edit" }, { type: "saveStarted" }, { type: "edit" }, { type: "saved", mtime: 2 });
    expect(state.status).toBe("dirty");
    expect(state.mtime).toBe(2);
  });

  it("a conflicting save moves to conflict and edits keep it there", () => {
    const { state } = run(initialDoc(1), { type: "edit" }, { type: "saveStarted" }, { type: "saveFailed", conflict: true }, { type: "edit" });
    expect(state.status).toBe("conflict");
  });

  it("other save failures become error and can be retried", () => {
    const r = run(initialDoc(1), { type: "edit" }, { type: "saveStarted" }, { type: "saveFailed", conflict: false });
    expect(r.state.status).toBe("error");
    expect(run(r.state, { type: "saveStarted" }).state.status).toBe("saving");
  });

  it("keepMine forces the next write and clears the conflict", () => {
    const c = run(initialDoc(1), { type: "edit" }, { type: "saveStarted" }, { type: "saveFailed", conflict: true });
    const k = run(c.state, { type: "keepMine" }).state;
    expect(k).toMatchObject({ status: "dirty", force: true });
    expect(run(k, { type: "saveStarted" }, { type: "saved", mtime: 9 }).state).toMatchObject({ status: "clean", force: false, mtime: 9 });
  });

  it("keepMine outside a conflict is a no-op", () => {
    const s = initialDoc(1);
    expect(reduceDoc(s, { type: "keepMine" }).state).toBe(s);
  });

  it("external change on a clean doc: replace when text differs, adopt mtime when same", () => {
    expect(run(initialDoc(1), { type: "external", mtime: 2, same: false })).toMatchObject({ effect: "replace", state: { status: "clean", mtime: 2 } });
    expect(run(initialDoc(1), { type: "external", mtime: 2, same: true })).toMatchObject({ effect: null, state: { mtime: 2 } });
  });

  it("ignores events carrying our own mtime", () => {
    const s = initialDoc(5);
    expect(reduceDoc(s, { type: "external", mtime: 5, same: false })).toEqual({ state: s, effect: null });
  });

  it("external change on a dirty doc raises a conflict unless the text is identical", () => {
    const dirty = run(initialDoc(1), { type: "edit" }).state;
    expect(run(dirty, { type: "external", mtime: 2, same: false })).toMatchObject({ effect: null, state: { status: "conflict" } });
    expect(run(dirty, { type: "external", mtime: 2, same: true }).state.status).toBe("clean");
  });

  it("an external event during our own write is rechecked after the save", () => {
    const saving = run(initialDoc(1), { type: "edit" }, { type: "saveStarted" }).state;
    const r = run(saving, { type: "external", mtime: 2, same: false });
    expect(r.state).toMatchObject({ status: "saving", recheck: true });
    expect(run(r.state, { type: "saved", mtime: 2 })).toMatchObject({ effect: "recheck", state: { recheck: false, status: "clean" } });
  });

  it("reload returns to clean", () => {
    const c = run(initialDoc(1), { type: "edit" }, { type: "saveStarted" }, { type: "saveFailed", conflict: true });
    expect(run(c.state, { type: "reloaded", mtime: 7 }).state).toMatchObject({ status: "clean", mtime: 7 });
  });
});

describe("NoteSession", () => {
  let text: string;
  let replaced: string[];
  let saved: NoteSaved[];
  let errors: unknown[];
  let disk: NoteContent;
  const write = vi.fn();
  const read = vi.fn();

  const make = () => {
    const hooks: SessionHooks = {
      getText: () => text,
      replaceText: (t) => {
        replaced.push(t);
        text = t;
      },
      onState: () => undefined,
      onSaved: (s) => saved.push(s),
      onRead: () => undefined,
      onError: (e) => errors.push(e),
    };
    return new NoteSession("n", 1, { write, read }, hooks);
  };

  beforeEach(() => {
    vi.useFakeTimers();
    text = "start";
    replaced = [];
    saved = [];
    errors = [];
    disk = { id: "n", title: "N", path: "n.md", text: "start", mtime: 1 };
    write.mockReset().mockImplementation(async (w: { text: string }) => ({ id: "n", title: "N", mtime: 2, text: w.text }));
    read.mockReset().mockImplementation(async () => disk);
  });
  afterEach(() => vi.useRealTimers());

  it("debounces: many edits produce one write 600 ms after the last", async () => {
    const s = make();
    text = "a";
    s.edit();
    await vi.advanceTimersByTimeAsync(AUTOSAVE_MS - 50);
    text = "ab";
    s.edit();
    await vi.advanceTimersByTimeAsync(AUTOSAVE_MS - 50);
    expect(write).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(60);
    expect(write).toHaveBeenCalledTimes(1);
    expect(write).toHaveBeenCalledWith({ id: "n", text: "ab", baseMtime: 1 });
    expect(s.state).toMatchObject({ status: "clean", mtime: 2 });
    expect(saved).toHaveLength(1);
  });

  it("uses the saved mtime as the next base", async () => {
    const s = make();
    text = "a";
    s.edit();
    await vi.advanceTimersByTimeAsync(AUTOSAVE_MS);
    text = "b";
    s.edit();
    await vi.advanceTimersByTimeAsync(AUTOSAVE_MS);
    expect(write).toHaveBeenLastCalledWith({ id: "n", text: "b", baseMtime: 2 });
  });

  it("Ctrl+S (save) writes immediately and cancels the timer", async () => {
    const s = make();
    text = "x";
    s.edit();
    await s.save();
    expect(write).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(AUTOSAVE_MS * 2);
    expect(write).toHaveBeenCalledTimes(1);
  });

  it("does nothing when there is nothing to save", async () => {
    await make().save();
    expect(write).not.toHaveBeenCalled();
  });

  it("flushes changes made during an in-flight save before a file operation", async () => {
    let finish!: (saved: NoteSaved) => void;
    write.mockReturnValueOnce(new Promise<NoteSaved>((resolve) => { finish = resolve; }));
    const s = make();
    text = "first";
    s.edit();
    void s.save();
    text = "latest";
    s.edit();
    const beforeMove = s.flushBeforeFileChange();
    expect(write).toHaveBeenCalledTimes(1);
    finish({ id: "n", title: "N", mtime: 2 });
    await beforeMove;
    expect(write).toHaveBeenLastCalledWith({ id: "n", text: "latest", baseMtime: 2 });
    expect(s.state.status).toBe("clean");
  });

  it("blocks a file operation when saving would overwrite an external change", async () => {
    write.mockRejectedValueOnce({ code: "conflict", message: "changed" });
    const s = make();
    text = "mine";
    s.edit();
    await expect(s.flushBeforeFileChange()).rejects.toThrow("Save or resolve changes");
    expect(s.state.status).toBe("conflict");
  });

  it("conflict: stops autosaving, Keep mine overwrites with baseMtime null", async () => {
    write.mockRejectedValueOnce({ code: "conflict", message: "changed" });
    const s = make();
    text = "mine";
    s.edit();
    await vi.advanceTimersByTimeAsync(AUTOSAVE_MS);
    expect(s.state.status).toBe("conflict");
    expect(errors).toHaveLength(0);
    text = "mine2";
    s.edit();
    await vi.advanceTimersByTimeAsync(AUTOSAVE_MS * 2);
    expect(write).toHaveBeenCalledTimes(1);
    s.keepMine();
    await vi.advanceTimersByTimeAsync(0);
    expect(write).toHaveBeenLastCalledWith({ id: "n", text: "mine2", baseMtime: null });
    expect(s.state.status).toBe("clean");
  });

  it("conflict: Reload replaces the buffer with the disk text", async () => {
    write.mockRejectedValueOnce({ code: "conflict", message: "changed" });
    const s = make();
    text = "mine";
    s.edit();
    await vi.advanceTimersByTimeAsync(AUTOSAVE_MS);
    disk = { ...disk, text: "theirs", mtime: 5 };
    await s.reload();
    expect(replaced).toEqual(["theirs"]);
    expect(s.state).toMatchObject({ status: "clean", mtime: 5 });
  });

  it("non-conflict failures surface as errors and stay retryable", async () => {
    write.mockRejectedValueOnce({ code: "io", message: "disk full" });
    const s = make();
    text = "x";
    s.edit();
    await vi.advanceTimersByTimeAsync(AUTOSAVE_MS);
    expect(s.state.status).toBe("error");
    expect(errors).toHaveLength(1);
    await s.save();
    expect(s.state.status).toBe("clean");
  });

  it("external change on a clean doc replaces the text; our own mtime is ignored", async () => {
    const s = make();
    await s.externalChanged();
    expect(replaced).toEqual([]);
    disk = { ...disk, text: "from disk", mtime: 3 };
    await s.externalChanged();
    expect(replaced).toEqual(["from disk"]);
    expect(s.state.mtime).toBe(3);
  });

  it("external change on a dirty doc raises the conflict instead of replacing", async () => {
    const s = make();
    text = "typing";
    s.edit();
    disk = { ...disk, text: "other", mtime: 3 };
    await s.externalChanged();
    expect(replaced).toEqual([]);
    expect(s.state.status).toBe("conflict");
    await vi.advanceTimersByTimeAsync(AUTOSAVE_MS * 2);
    expect(write).not.toHaveBeenCalled();
  });

  it("the echo of our own save (same mtime) does not disturb the editor", async () => {
    const s = make();
    text = "mine";
    s.edit();
    await vi.advanceTimersByTimeAsync(AUTOSAVE_MS);
    disk = { ...disk, text: "mine", mtime: 2 };
    await s.externalChanged();
    expect(replaced).toEqual([]);
    expect(s.state.status).toBe("clean");
  });

  it("dispose flushes pending edits", async () => {
    const s = make();
    text = "last words";
    s.edit();
    s.dispose();
    await vi.advanceTimersByTimeAsync(0);
    expect(write).toHaveBeenCalledWith({ id: "n", text: "last words", baseMtime: 1 });
  });
});
