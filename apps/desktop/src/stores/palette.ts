import { create } from "zustand";
import type { SearchHit } from "../bindings/SearchHit";
import type { SearchKind } from "../bindings/SearchKind";
import { searchQuery } from "../ipc/search";
import { workbenchVisible } from "../lib/workbenchVisibility";
import { reportError } from "./toast";

export const DEBOUNCE_MS = 40;
export const RESULT_LIMIT = 50;
const kinds: SearchKind[] = ["note", "paper", "sota", "command"];
if (workbenchVisible.lab) kinds.push("run", "hypothesis");

/** Monotonic request counter: only the latest request may write results. */
let seq = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

interface PaletteState {
  open: boolean;
  query: string;
  hits: SearchHit[];
  selected: number;
  show: () => void;
  hide: () => void;
  setQuery: (text: string) => void;
  /** Immediate (non-debounced) search; stale responses are dropped. */
  search: (text: string) => Promise<void>;
  move: (delta: number) => void;
}

export const usePalette = create<PaletteState>((set, get) => ({
  open: false,
  query: "",
  hits: [],
  selected: 0,
  show: () => {
    set({ open: true, query: "", hits: [], selected: 0 });
    void get().search("");
  },
  hide: () => {
    seq++;
    clearTimeout(timer);
    set({ open: false });
  },
  setQuery: (text) => {
    set({ query: text });
    clearTimeout(timer);
    timer = setTimeout(() => void get().search(text), DEBOUNCE_MS);
  },
  search: async (text) => {
    const mine = ++seq;
    try {
      const hits = await searchQuery({ text, limit: RESULT_LIMIT, kinds });
      if (mine !== seq) return;
      set({ hits, selected: 0 });
    } catch (e) {
      if (mine === seq) reportError(e);
    }
  },
  move: (delta) => {
    const n = get().hits.length;
    if (n === 0) return;
    set({ selected: (get().selected + delta + n) % n });
  },
}));
