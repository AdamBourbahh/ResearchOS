import type { NoteContent } from "../bindings/NoteContent";
import type { NoteSaved } from "../bindings/NoteSaved";
import type { NoteWrite } from "../bindings/NoteWrite";
import { isIpcError } from "../ipc/core";

export type SaveStatus = "clean" | "dirty" | "saving" | "conflict" | "error";

/** Pure bookkeeping for one open note; the text itself lives in the editor. */
export interface DocState {
  status: SaveStatus;
  /** mtime of the file version the editor text is based on. */
  mtime: number;
  /** Counts edits; compared with `inflightRev` to know whether a save caught everything. */
  rev: number;
  inflightRev: number;
  /** After "Keep mine": the next save overwrites unconditionally. */
  force: boolean;
  /** An external change arrived while our own write was in flight. */
  recheck: boolean;
}

export type DocEvent =
  | { type: "edit" }
  | { type: "saveStarted" }
  | { type: "saved"; mtime: number }
  | { type: "saveFailed"; conflict: boolean }
  /** The file changed on disk: `same` = its text equals the editor's text. */
  | { type: "external"; mtime: number; same: boolean }
  | { type: "reloaded"; mtime: number }
  | { type: "keepMine" };

/** What the caller must do besides storing the state. */
export type DocEffect = "replace" | "recheck" | null;

export function initialDoc(mtime: number): DocState {
  return { status: "clean", mtime, rev: 0, inflightRev: 0, force: false, recheck: false };
}

export function reduceDoc(s: DocState, e: DocEvent): { state: DocState; effect: DocEffect } {
  switch (e.type) {
    case "edit": {
      const status = s.status === "conflict" || s.status === "saving" ? s.status : "dirty";
      return { state: { ...s, rev: s.rev + 1, status }, effect: null };
    }
    case "saveStarted":
      if (s.status !== "dirty" && s.status !== "error") return { state: s, effect: null };
      return { state: { ...s, status: "saving", inflightRev: s.rev }, effect: null };
    case "saved":
      return {
        state: { ...s, mtime: e.mtime, force: false, recheck: false, status: s.rev === s.inflightRev ? "clean" : "dirty" },
        effect: s.recheck ? "recheck" : null,
      };
    case "saveFailed":
      return { state: { ...s, status: e.conflict ? "conflict" : "error" }, effect: null };
    case "external":
      if (s.status === "saving") return { state: { ...s, recheck: true }, effect: null };
      if (e.mtime === s.mtime || s.status === "conflict") return { state: s, effect: null };
      if (s.status === "clean") {
        return { state: { ...s, mtime: e.mtime }, effect: e.same ? null : "replace" };
      }
      if (e.same) return { state: { ...s, mtime: e.mtime, status: "clean", inflightRev: s.rev, force: false }, effect: null };
      return { state: { ...s, status: "conflict" }, effect: null };
    case "reloaded":
      return { state: { ...s, mtime: e.mtime, status: "clean", inflightRev: s.rev, force: false, recheck: false }, effect: null };
    case "keepMine":
      return s.status === "conflict" ? { state: { ...s, status: "dirty", force: true }, effect: null } : { state: s, effect: null };
  }
}

export interface SessionDeps {
  write: (w: NoteWrite) => Promise<NoteSaved>;
  read: (id: string) => Promise<NoteContent>;
}

export interface SessionHooks {
  getText: () => string;
  /** Put disk text into the editor without counting it as an edit. */
  replaceText: (text: string) => void;
  onState: (s: DocState) => void;
  onSaved: (saved: NoteSaved, text: string) => void;
  /** Disk read that produced a fresh version (external change or reload). */
  onRead: (c: NoteContent) => void;
  onError: (e: unknown) => void;
}

export const AUTOSAVE_MS = 600;

/** Debounced autosave + conflict handling for one note. Framework-free so it can be tested with fake timers. */
export class NoteSession {
  private s: DocState;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private disposed = false;
  private pending: Promise<void> | null = null;

  constructor(
    private readonly id: string,
    mtime: number,
    private readonly deps: SessionDeps,
    private readonly hooks: SessionHooks,
    private readonly debounceMs = AUTOSAVE_MS,
  ) {
    this.s = initialDoc(mtime);
  }

  get state(): DocState {
    return this.s;
  }

  private dispatch(e: DocEvent): DocEffect {
    const r = reduceDoc(this.s, e);
    this.s = r.state;
    this.hooks.onState(this.s);
    return r.effect;
  }

  /** Call for every user edit. */
  edit(): void {
    this.dispatch({ type: "edit" });
    this.schedule();
  }

  private schedule(): void {
    clearTimeout(this.timer);
    if (this.s.status !== "dirty") return;
    this.timer = setTimeout(() => void this.save(), this.debounceMs);
  }

  /** Save now (Ctrl+S, pane close). No-op unless there is something to save. */
  async save(): Promise<void> {
    clearTimeout(this.timer);
    if (this.pending) return this.pending;
    if (this.s.status !== "dirty" && this.s.status !== "error") return;
    this.pending = this.write();
    try {
      await this.pending;
    } finally {
      this.pending = null;
    }
    if (this.s.status === "dirty") {
      if (this.disposed) await this.save();
      else this.schedule();
    }
  }

  async flushBeforeFileChange(): Promise<void> {
    await this.save();
    while (this.s.status === "dirty") await this.save();
    if (this.s.status !== "clean") {
      throw new Error(`Save or resolve changes in "${this.id}" before changing workspace files.`);
    }
  }

  private async write(): Promise<void> {
    this.dispatch({ type: "saveStarted" });
    try {
      const text = this.hooks.getText();
      const saved = await this.deps.write({ id: this.id, text, baseMtime: this.s.force ? null : this.s.mtime });
      const effect = this.dispatch({ type: "saved", mtime: saved.mtime });
      this.hooks.onSaved(saved, text);
      if (effect === "recheck" && !this.disposed) await this.externalChanged();
    } catch (e) {
      const conflict = isIpcError(e) && e.code === "conflict";
      this.dispatch({ type: "saveFailed", conflict });
      if (!conflict || this.disposed) this.hooks.onError(conflict ? { code: "conflict", message: "Changes to a closed note were not saved: the file changed on disk." } : e);
    }
  }

  /** The note's file may have changed (index event, or just opened). */
  async externalChanged(): Promise<void> {
    if (this.disposed) return;
    let c: NoteContent;
    try {
      c = await this.deps.read(this.id);
    } catch {
      return; // deleted or unreadable: keep the buffer, a save will surface the problem
    }
    if (this.disposed || c.mtime === this.s.mtime) return;
    const effect = this.dispatch({ type: "external", mtime: c.mtime, same: c.text === this.hooks.getText() });
    if (effect === "replace") {
      this.hooks.replaceText(c.text);
      this.hooks.onRead(c);
    }
  }

  /** "Reload" in the conflict banner: discard the buffer for the disk version. */
  async reload(): Promise<void> {
    try {
      const c = await this.deps.read(this.id);
      this.hooks.replaceText(c.text);
      this.dispatch({ type: "reloaded", mtime: c.mtime });
      this.hooks.onRead(c);
    } catch (e) {
      this.hooks.onError(e);
    }
  }

  /** "Keep mine (overwrite)". */
  keepMine(): void {
    this.dispatch({ type: "keepMine" });
    void this.save();
  }

  /** Flush pending edits and stop; the in-flight save still completes. */
  dispose(): void {
    clearTimeout(this.timer);
    if (this.disposed) return;
    this.disposed = true;
    void this.save();
  }
}
