import { create } from "zustand";
import type { CliTemplate } from "../bindings/CliTemplate";
import { cliTemplates, cliTrust } from "../ipc/agents";
import { reportError } from "./toast";

interface CliState {
  templates: CliTemplate[];
  loaded: boolean;
  load: () => Promise<void>;
  /** Persist trust for this exact command (Rust returns the updated template). */
  trust: (templateId: string) => Promise<CliTemplate | null>;
}

export const useCli = create<CliState>((set, get) => ({
  templates: [],
  loaded: false,
  load: async () => {
    try {
      set({ templates: await cliTemplates(), loaded: true });
    } catch (e) {
      set({ loaded: true });
      reportError(e);
    }
  },
  trust: async (templateId) => {
    try {
      const updated = await cliTrust(templateId);
      set({ templates: get().templates.map((t) => (t.id === updated.id ? updated : t)) });
      return updated;
    } catch (e) {
      reportError(e);
      return null;
    }
  },
}));

const NEEDS_QUOTES = /[\s"'$\\`]/;

/** Shell-style rendering of an argv so the user sees exactly what will run. */
export function formatArgv(argv: string[]): string {
  const quote = (a: string) => (a === "" || NEEDS_QUOTES.test(a) ? '"' + a.replace(/(["\\$`])/g, "\\$1") + '"' : a);
  return argv.map(quote).join(" ");
}
