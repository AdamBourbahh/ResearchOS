import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { installChords } from "./chords";
import { CHORD_MAP, NAV_ITEMS } from "./nav";

const press = (key: string, target: EventTarget = document.body, init: KeyboardEventInit = {}) =>
  target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init }));

describe("navigation chords", () => {
  const run = vi.fn();
  const onHelp = vi.fn();
  let off: () => void;
  beforeEach(() => {
    vi.useFakeTimers();
    run.mockReset();
    onHelp.mockReset();
    off = installChords(window, { map: CHORD_MAP, run, onHelp });
  });
  afterEach(() => {
    off();
    vi.useRealTimers();
  });

  it("g then t opens Tasks, g then h opens Today", () => {
    press("g");
    press("t");
    press("g");
    press("h");
    expect(run.mock.calls).toEqual([["planner.tasks"], ["planner.today"]]);
  });

  it("has one unique chord per rail entry", () => {
    const keys = NAV_ITEMS.map((i) => i.chord);
    expect(new Set(keys).size).toBe(keys.length);
    expect(Object.keys(CHORD_MAP)).toHaveLength(NAV_ITEMS.length);
  });

  it("ignores an unknown second key and expires after a pause", () => {
    press("g");
    press("z");
    press("t");
    expect(run).not.toHaveBeenCalled();
    press("g");
    vi.advanceTimersByTime(1500);
    press("t");
    expect(run).not.toHaveBeenCalled();
  });

  it("does nothing while typing in an input, a textarea or the editor", () => {
    const input = document.createElement("input");
    const editor = document.createElement("div");
    editor.className = "cm-editor";
    const inner = document.createElement("div");
    editor.append(inner);
    document.body.append(input, editor);
    for (const el of [input, inner]) {
      press("g", el);
      press("t", el);
      press("?", el);
    }
    expect(run).not.toHaveBeenCalled();
    expect(onHelp).not.toHaveBeenCalled();
    input.remove();
    editor.remove();
  });

  it("? opens the help, and modifier combos never start a chord", () => {
    press("?", document.body, { shiftKey: true });
    expect(onHelp).toHaveBeenCalledTimes(1);
    press("g", document.body, { ctrlKey: true });
    press("t");
    expect(run).not.toHaveBeenCalled();
  });
});
