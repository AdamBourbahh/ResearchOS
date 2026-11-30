import { create } from "zustand";

interface UiState {
  sidebarOpen: boolean;
  /** Welcome screen shown over an open workspace (New workspace / Open). */
  welcomeOpen: boolean;
  switcherOpen: boolean;
  toggleSidebar: () => void;
  setWelcomeOpen: (v: boolean) => void;
  setSwitcherOpen: (v: boolean) => void;
}

export const useUi = create<UiState>((set, get) => ({
  sidebarOpen: true,
  welcomeOpen: false,
  switcherOpen: false,
  toggleSidebar: () => set({ sidebarOpen: !get().sidebarOpen }),
  setWelcomeOpen: (welcomeOpen) => set({ welcomeOpen }),
  setSwitcherOpen: (switcherOpen) => set({ switcherOpen }),
}));