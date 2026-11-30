type KatexModule = typeof import("katex").default;

let mod: KatexModule | null = null;
let pending: Promise<void> | null = null;

export const katexLoaded = (): boolean => mod !== null;

/** Load KaTeX and its stylesheet/fonts on first use (separate chunk). */
export function loadKatex(): Promise<void> {
  pending ??= Promise.all([import("katex"), import("katex/dist/katex.min.css")]).then(([m]) => {
    mod = m.default;
  });
  return pending;
}

/** Render TeX into `el`; never throws (errors show inline, muted). Returns false when KaTeX is not loaded yet. */
export function renderMath(el: HTMLElement, body: string, display: boolean): boolean {
  if (!mod) return false;
  try {
    mod.render(body, el, { displayMode: display, throwOnError: false, strict: "ignore", output: "html" });
  } catch (e) {
    el.textContent = body;
    el.classList.add("cm-math-error");
    el.title = e instanceof Error ? e.message : "Invalid TeX";
  }
  return true;
}
