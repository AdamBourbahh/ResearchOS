import { create } from "zustand";

const KEY = "researchos.editor.vim";

function read(): boolean {
  try {
    return localStorage.getItem(KEY) === "1";
  } catch {
    return false;
  }
}

interface EditorPrefs {
  vim: boolean;
  toggleVim: () => void;
}

export const useEditorPrefs = create<EditorPrefs>((set, get) => ({
  vim: read(),
  toggleVim: () => {
    const vim = !get().vim;
    set({ vim });
    try {
      localStorage.setItem(KEY, vim ? "1" : "0");
    } catch {
      /* storage unavailable: preference lasts for the session */
    }
  },
}));
