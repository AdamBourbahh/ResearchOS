import { create } from "zustand";

interface UiState {
  sidebarOpen: boolean;
  /** Welcome screen shown over an open workspace (New workspace / Open). */
  welcomeOpen: boolean;
  switcherOpen: boolean;
  /** Backlinks section of note panes; remembered for the session. */
  backlinksOpen: boolean;
  newNoteOpen: boolean;
  noteFolder: string | null;
  noteFilesBusy: boolean;
  /** Navigation rail: icons only when false. */
  railExpanded: boolean;
  shortcutsOpen: boolean;
  /** Right-hand Workspace Assistant panel. */
  assistantOpen: boolean;
  setAssistantOpen: (v: boolean) => void;
  toggleRail: () => void;
  setShortcutsOpen: (v: boolean) => void;
  showSidebar: () => void;
  toggleSidebar: () => void;
  setWelcomeOpen: (v: boolean) => void;
  setSwitcherOpen: (v: boolean) => void;
  toggleBacklinks: () => void;
  setNewNoteOpen: (v: boolean) => void;
  setNoteFolder: (folder: string | null) => void;
  /** Note panes (by leaf id) showing the rendered reading view instead of the editor. */
  reading: Readonly<Record<string, boolean>>;
  toggleReading: (leafId: string) => void;
}

const RAIL_KEY = "researchos.rail.expanded";
function readRail(): boolean {
  try {
    return localStorage.getItem(RAIL_KEY) !== "0";
  } catch {
    return true;
  }
}

export const useUi = create<UiState>((set, get) => ({
  railExpanded: readRail(),
  shortcutsOpen: false,
  assistantOpen: false,
  setAssistantOpen: (assistantOpen) => set({ assistantOpen }),
  toggleRail: () => {
    const railExpanded = !get().railExpanded;
    set({ railExpanded });
    try {
      localStorage.setItem(RAIL_KEY, railExpanded ? "1" : "0");
    } catch { /* preference stays in memory */ }
  },
  setShortcutsOpen: (shortcutsOpen) => set({ shortcutsOpen }),
  showSidebar: () => set({ sidebarOpen: true }),
  sidebarOpen: true,
  welcomeOpen: false,
  switcherOpen: false,
  backlinksOpen: false,
  newNoteOpen: false,
  noteFolder: null,
  noteFilesBusy: false,
  toggleSidebar: () => set({ sidebarOpen: !get().sidebarOpen }),
  setWelcomeOpen: (welcomeOpen) => set({ welcomeOpen }),
  setSwitcherOpen: (switcherOpen) => set({ switcherOpen }),
  toggleBacklinks: () => set({ backlinksOpen: !get().backlinksOpen }),
  setNewNoteOpen: (newNoteOpen) => set({ newNoteOpen }),
  setNoteFolder: (noteFolder) => set({ noteFolder }),
  reading: {},
  toggleReading: (leafId) => set({ reading: { ...get().reading, [leafId]: !get().reading[leafId] } }),
}));
