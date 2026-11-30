import { create } from "zustand";

interface UiState {
  sidebarOpen: boolean;
  /** Welcome screen shown over an open workspace (New workspace / Open). */
  welcomeOpen: boolean;
  switcherOpen: boolean;
  /** Backlinks section of note panes; remembered for the session. */
  backlinksOpen: boolean;
  newNoteOpen: boolean;
  toggleSidebar: () => void;
  setWelcomeOpen: (v: boolean) => void;
  setSwitcherOpen: (v: boolean) => void;
  toggleBacklinks: () => void;
  setNewNoteOpen: (v: boolean) => void;
}

export const useUi = create<UiState>((set, get) => ({
  sidebarOpen: true,
  welcomeOpen: false,
  switcherOpen: false,
  backlinksOpen: false,
  newNoteOpen: false,
  toggleSidebar: () => set({ sidebarOpen: !get().sidebarOpen }),
  setWelcomeOpen: (welcomeOpen) => set({ welcomeOpen }),
  setSwitcherOpen: (switcherOpen) => set({ switcherOpen }),
  toggleBacklinks: () => set({ backlinksOpen: !get().backlinksOpen }),
  setNewNoteOpen: (newNoteOpen) => set({ newNoteOpen }),
}));
