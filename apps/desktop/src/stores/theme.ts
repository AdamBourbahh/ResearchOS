import { create } from "zustand";

export type Theme = "dark" | "light";
const KEY = "researchos.theme";

function readStored(): Theme {
  try {
    return localStorage.getItem(KEY) === "light" ? "light" : "dark";
  } catch {
    return "dark";
  }
}

function apply(theme: Theme): void {
  document.documentElement.dataset.theme = theme;
  try {
    localStorage.setItem(KEY, theme);
  } catch {
    /* storage unavailable: theme still applies for this session */
  }
}

interface ThemeState { theme: Theme; set: (t: Theme) => void; toggle: () => void }

export const useTheme = create<ThemeState>((set, get) => ({
  theme: readStored(),
  set: (theme) => {
    apply(theme);
    set({ theme });
  },
  toggle: () => get().set(get().theme === "dark" ? "light" : "dark"),
}));

/** Apply the persisted theme before first paint. */
export function initTheme(): void {
  document.documentElement.dataset.theme = useTheme.getState().theme;
}