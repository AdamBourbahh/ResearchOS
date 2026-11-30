import { type Completion, type CompletionContext, type CompletionResult } from "@codemirror/autocomplete";
import { completeLinks } from "../ipc/links";
import { completionEdit, detectTrigger } from "../lib/links";

export const COMPLETE_DEBOUNCE_MS = 60;
const LIMIT = 20;

let seq = 0;

/** `[[`/`![[` -> notes, `[@` -> papers. Debounced; responses to superseded queries are dropped. */
export async function linkSource(ctx: CompletionContext): Promise<CompletionResult | null> {
  const line = ctx.state.doc.lineAt(ctx.pos);
  const trig = detectTrigger(line.text.slice(0, ctx.pos - line.from));
  if (!trig) return null;
  const mine = ++seq;
  await new Promise((r) => setTimeout(r, COMPLETE_DEBOUNCE_MS));
  if (mine !== seq || ctx.aborted) return null;
  let items;
  try {
    items = await completeLinks({ kind: trig.kind, prefix: trig.prefix, limit: LIMIT });
  } catch {
    return null; // completion is best-effort; the editor keeps working
  }
  if (mine !== seq || ctx.aborted) return null;
  const options: Completion[] = items.map((it) => ({
    label: it.label,
    detail: it.detail ?? undefined,
    type: it.kind === "paper" ? "constant" : "text",
    apply: (view, _c, from, to) => {
      const after = view.state.doc.lineAt(to);
      const edit = completionEdit(it.insert, it.kind, after.text.slice(to - after.from));
      view.dispatch({
        changes: { from, to: to + edit.consume, insert: edit.text },
        selection: { anchor: from + edit.text.length },
        userEvent: "input.complete",
      });
    },
  }));
  return { from: line.from + trig.prefixStart, options, filter: false };
}
