import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SearchHit } from "../bindings/SearchHit";

const searchQuery = vi.hoisted(() => vi.fn());
vi.mock("../ipc/search", () => ({ searchQuery }));

import { DEBOUNCE_MS, usePalette } from "./palette";

const hit = (title: string): SearchHit => ({ kind: "note", refId: title, title, snippet: null, titleMatches: [], score: 1, workspace: null });

function deferred<T>() {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => (resolve = r));
  return { promise, resolve };
}

describe("palette store", () => {
  beforeEach(() => {
    vi.useRealTimers();
    searchQuery.mockReset();
    usePalette.setState({ open: false, query: "", hits: [], selected: 0 });
  });

  it("drops a stale response that resolves after a newer one", async () => {
    const first = deferred<SearchHit[]>();
    const second = deferred<SearchHit[]>();
    searchQuery.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const p1 = usePalette.getState().search("a");
    const p2 = usePalette.getState().search("ab");
    second.resolve([hit("new")]);
    await p2;
    first.resolve([hit("old")]);
    await p1;
    expect(usePalette.getState().hits.map((h) => h.title)).toEqual(["new"]);
  });

  it("drops responses that arrive after the palette closed", async () => {
    const d = deferred<SearchHit[]>();
    searchQuery.mockReturnValueOnce(d.promise);
    const p = usePalette.getState().search("x");
    usePalette.getState().hide();
    d.resolve([hit("late")]);
    await p;
    expect(usePalette.getState().hits).toEqual([]);
  });

  it("debounces typing into a single query", async () => {
    vi.useFakeTimers();
    searchQuery.mockResolvedValue([]);
    const { setQuery } = usePalette.getState();
    setQuery("a");
    setQuery("ab");
    setQuery("abc");
    expect(searchQuery).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(DEBOUNCE_MS + 1);
    expect(searchQuery).toHaveBeenCalledTimes(1);
    expect(searchQuery.mock.calls[0]?.[0]).toMatchObject({ text: "abc", kinds: ["note", "paper", "sota", "command", "run", "hypothesis"] });
  });

  it("moves the selection with wrap-around", () => {
    usePalette.setState({ hits: [hit("a"), hit("b"), hit("c")], selected: 0 });
    usePalette.getState().move(-1);
    expect(usePalette.getState().selected).toBe(2);
    usePalette.getState().move(1);
    expect(usePalette.getState().selected).toBe(0);
  });
});
