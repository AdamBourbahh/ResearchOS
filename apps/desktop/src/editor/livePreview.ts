import { StateEffect, StateField, type EditorState } from "@codemirror/state";
import { Decoration, EditorView, type DecorationSet } from "@codemirror/view";
import { frontmatterEnd } from "../lib/frontmatter";
import { embedTypeOf, scanLinks, type LinkToken } from "../lib/links";
import { findMathRanges, type MathRange } from "../lib/math";
import { workbenchVisible } from "../lib/workbenchVisibility";
import { katexLoaded } from "./katex";
import { EmbedWidget, MathWidget } from "./widgets";

interface Parsed { math: MathRange[]; links: LinkToken[]; frontmatterEnd: number | null }
interface Value { parsed: Parsed; embedRev: number; deco: DecorationSet }

/** Re-render embeds (an index event or save may have changed their source). */
export const refreshEmbeds = StateEffect.define<null>();
/** KaTeX finished loading: swap the source placeholders for rendered math. */
export const mathReady = StateEffect.define<null>();

const LINK_CLASS = { wikilink: "cm-wikilink", transclusion: "cm-transclude", citation: "cm-cite" } as const;
const LINK_TITLE = "Ctrl+click to open";

function parse(text: string): Parsed {
  // frontmatter is plain YAML: no math, links or embeds inside it
  const fm = frontmatterEnd(text);
  const off = fm ?? 0;
  const body = fm === null ? text : text.slice(fm);
  const shift = <T extends { from: number; to: number }>(xs: T[]): T[] => (off ? xs.map((x) => ({ ...x, from: x.from + off, to: x.to + off })) : xs);
  return { math: shift(findMathRanges(body)), links: shift(scanLinks(body)), frontmatterEnd: fm };
}

function build(state: EditorState, p: Parsed, rev: number): DecorationSet {
  const items: { from: number; to: number; deco: Decoration }[] = [];
  const sel = state.selection.ranges;
  const doc = state.doc;
  const ready = katexLoaded();

  if (p.frontmatterEnd !== null) {
    const last = doc.lineAt(p.frontmatterEnd).number;
    for (let n = 1; n <= last; n++) items.push({ from: doc.line(n).from, to: doc.line(n).from, deco: Decoration.line({ class: "cm-frontmatter" }) });
  }

  for (const t of p.links) {
    const embed = embedTypeOf(t.target);
    const active = workbenchVisible.lab || (embed !== "chart" && embed !== "hypothesis");
    const deco = Decoration.mark({ class: LINK_CLASS[t.kind], attributes: active ? { title: LINK_TITLE } : {} });
    const bar = t.kind === "wikilink" ? t.inner.indexOf("|") : -1;
    const alias = bar >= 0 ? t.inner.slice(bar + 1).trim() : "";
    const line = doc.lineAt(t.from);
    const editing = sel.some((r) => r.from <= line.to && r.to >= line.from);
    if (alias && !editing) {
      const afterBar = t.inner.slice(bar + 1);
      const from = t.from + 2 + bar + 1 + afterBar.length - afterBar.trimStart().length;
      const to = from + alias.length;
      items.push({ from: t.from, to: from, deco: Decoration.replace({}) });
      items.push({ from, to, deco });
      items.push({ from: to, to: t.to, deco: Decoration.replace({}) });
    } else {
      items.push({ from: t.from, to: t.to, deco });
    }
    if (t.kind === "transclusion") {
      items.push({ from: doc.lineAt(t.to).to, to: doc.lineAt(t.to).to, deco: Decoration.widget({ widget: new EmbedWidget(t.target, rev), side: 1 }) });
    }
  }
  for (const m of p.math) {
    const editing = sel.some((r) => r.from <= m.to && r.to >= m.from);
    if (editing) {
      items.push({ from: m.from, to: m.to, deco: Decoration.mark({ class: "cm-math-src" }) });
      continue;
    }
    // Never block:true. A block-replace widget over the $$ lines made CodeMirror misread DOM-driven
    // edits typed after it (insertText with a newline) and delete the blank lines following the widget.
    // Display math and embeds are inline widgets styled display:block instead (no block widgets anywhere).
    items.push({ from: m.from, to: m.to, deco: Decoration.replace({ widget: new MathWidget(m.body, m.display, ready) }) });
  }
  return Decoration.set(items.map((i) => i.deco.range(i.from, i.to)), true);
}

export const livePreview = StateField.define<Value>({
  create(state) {
    const parsed = parse(state.doc.toString());
    return { parsed, embedRev: 0, deco: build(state, parsed, 0) };
  },
  update(v, tr) {
    const bump = tr.effects.some((e) => e.is(refreshEmbeds));
    const ready = tr.effects.some((e) => e.is(mathReady));
    if (!tr.docChanged && !tr.selection && !bump && !ready) return v;
    const parsed = tr.docChanged ? parse(tr.newDoc.toString()) : v.parsed;
    const embedRev = bump ? v.embedRev + 1 : v.embedRev;
    return { parsed, embedRev, deco: build(tr.state, parsed, embedRev) };
  },
  provide: (f) => EditorView.decorations.from(f, (v) => v.deco),
});

export function parsedLinks(state: EditorState): readonly LinkToken[] {
  return state.field(livePreview).parsed.links;
}

export function hasMath(state: EditorState): boolean {
  return state.field(livePreview).parsed.math.length > 0;
}
