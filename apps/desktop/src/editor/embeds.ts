import { noteRead, noteResolve } from "../ipc/notes";
import { previewOf, type EmbedPreview } from "../lib/embed";

export interface EmbedResult { id: string; title: string; preview: EmbedPreview }

const cache = new Map<string, Promise<EmbedResult | null>>();

/** Resolve a `![[target]]` and read its text; cached until the next index event or save. */
export function loadEmbed(target: string): Promise<EmbedResult | null> {
  let p = cache.get(target);
  if (!p) {
    p = (async () => {
      const id = await noteResolve(target);
      if (!id) return null;
      const c = await noteRead(id);
      return { id, title: c.title, preview: previewOf(c.text, target) };
    })();
    cache.set(target, p);
    p.catch(() => cache.delete(target));
  }
  return p;
}

export function clearEmbedCache(): void {
  cache.clear();
}
