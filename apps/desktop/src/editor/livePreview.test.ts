import { ensureSyntaxTree } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { describe, expect, it } from "vitest";
import { ATTENTION } from "./fixtures";
import { livePreview } from "./livePreview";
import { markdownExt } from "./markdown";
import { EmbedWidget, MathWidget } from "./widgets";

function mount(doc: string): EditorView {
  const parent = document.createElement("div");
  document.body.append(parent);
  return new EditorView({ parent, state: EditorState.create({ doc, extensions: [markdownExt, livePreview] }) });
}

const decos = (view: EditorView) => {
  const out: { from: number; to: number; spec: Record<string, unknown> }[] = [];
  view.state.field(livePreview).deco.between(0, view.state.doc.length, (from, to, v) => {
    out.push({ from, to, spec: v.spec as Record<string, unknown> });
  });
  return out;
};

describe("math decorations never use block replacement", () => {
  // A block-replace widget over the `$$` lines made CodeMirror misread DOM-driven edits typed after
  // it (insertText with a newline) and delete the blank lines after the widget.
  it("renders display and inline math as inline replace widgets", () => {
    const view = mount(ATTENTION);
    const math = decos(view).filter((d) => d.spec.widget instanceof MathWidget);
    expect(math).toHaveLength(2);
    for (const d of math) expect(d.spec.block).not.toBe(true);
    view.destroy();
  });
});

const EMBED_DOC = "# T\n\n![[attention]]\n\nRelated: [[X]].\n";

describe("embeds never use block widgets", () => {
  it("renders transclusions as inline widgets", () => {
    const view = mount(EMBED_DOC);
    const embeds = decos(view).filter((d) => d.spec.widget instanceof EmbedWidget);
    expect(embeds).toHaveLength(1);
    expect(embeds[0]!.spec.block).not.toBe(true);
    view.destroy();
  });

  it("typing after an embed keeps the blank line that follows it", () => {
    const view = mount(EMBED_DOC);
    view.dispatch({ changes: { from: EMBED_DOC.length, insert: "\nEmbed probe." } });
    expect(view.state.doc.toString()).toBe(`${EMBED_DOC}\nEmbed probe.`);
    view.destroy();
  });
});

describe("typing around rendered math keeps every other byte", () => {
  const typed = ["\nAutosave probe line.", "\n[[trans", "\n[@vas"];

  it("appending at the end leaves the document identical apart from the insertions", () => {
    const view = mount(ATTENTION);
    let expected = ATTENTION;
    for (const t of typed) {
      const end = view.state.doc.length;
      view.dispatch({ changes: { from: end, insert: t }, selection: { anchor: end + t.length } });
      expected += t;
      expect(view.state.doc.toString()).toBe(expected);
    }
    view.destroy();
  });

  it("selection moves through the widget range (Ctrl+End, click, arrows) never edit the text", () => {
    const view = mount(ATTENTION);
    const len = view.state.doc.length;
    for (const pos of [len, 0, ATTENTION.indexOf("$$") + 3, ATTENTION.indexOf("See"), len]) view.dispatch({ selection: { anchor: pos } });
    expect(view.state.doc.toString()).toBe(ATTENTION);
    view.destroy();
  });

  it("holds with a transclusion block widget in the document too", () => {
    const doc = `${ATTENTION}\n![[Transformer]]\n\nend\n`;
    const view = mount(doc);
    view.dispatch({ changes: { from: view.state.doc.length, insert: "\nmore" } });
    expect(view.state.doc.toString()).toBe(`${doc}\nmore`);
    view.destroy();
  });
});

describe("YAML frontmatter", () => {
  it("is not parsed as Markdown and gets no math/link decorations", () => {
    const doc = "---\ntitle: $x$ and [[Alpha]] and [@k]\nnote: **bold**\n---\n# Heading\n\nBody [[Beta]] $y$\n";
    const view = mount(doc);
    const tree = ensureSyntaxTree(view.state, view.state.doc.length, 5000)!;
    const names: string[] = [];
    tree.iterate({ enter: (n) => void names.push(`${n.name}@${n.from}`) });
    const fmEnd = doc.indexOf("\n# Heading");
    expect(names).toContain("Frontmatter@0");
    expect(names.some((n) => /^(SetextHeading\d|StrongEmphasis|Emphasis|HorizontalRule)@/.test(n) && parseInt(n.split("@")[1]!, 10) < fmEnd)).toBe(false);
    expect(names).toContain(`ATXHeading1@${fmEnd + 1}`);

    const ds = decos(view);
    expect(ds.filter((d) => d.from < fmEnd && d.to > d.from)).toEqual([]); // no marks/replacements inside
    expect(ds.filter((d) => d.spec.class === "cm-frontmatter")).toHaveLength(4);
    expect(ds.some((d) => d.from > fmEnd && d.spec.class === "cm-wikilink")).toBe(true);
    expect(ds.some((d) => d.from > fmEnd && d.spec.widget instanceof MathWidget)).toBe(true);
    view.destroy();
  });

  it("only applies on line 1 and when closed", () => {
    for (const doc of ["intro\n---\ntitle: x\n---\n", "---\ntitle: x\nnever closed\n"]) {
      const view = mount(doc);
      const tree = ensureSyntaxTree(view.state, view.state.doc.length, 5000)!;
      let found = false;
      tree.iterate({ enter: (n) => void (found ||= n.name === "Frontmatter") });
      expect(found).toBe(false);
      expect(decos(view).filter((d) => d.spec.class === "cm-frontmatter")).toHaveLength(0);
      view.destroy();
    }
  });
});
