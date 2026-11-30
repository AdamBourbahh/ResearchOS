import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import type { MarkdownConfig } from "@lezer/markdown";
import { frontmatterEnd } from "../lib/frontmatter";

/** Keeps `---` ... `---` on line 1 out of Markdown (otherwise `---` makes setext headings of the keys). */
const Frontmatter: MarkdownConfig = {
  defineNodes: [{ name: "Frontmatter", block: true }],
  parseBlock: [
    {
      name: "Frontmatter",
      before: "LinkReference",
      parse(cx, line) {
        if (cx.lineStart !== 0) return false;
        // BlockContext.input is @internal but stable; without it we simply skip frontmatter handling
        const input = (cx as unknown as { input?: { length: number; read(from: number, to: number): string } }).input;
        if (!input) return false;
        const end = frontmatterEnd(input.read(0, input.length));
        if (end === null) return false;
        while (cx.lineStart + line.text.length < end) cx.nextLine();
        cx.nextLine();
        cx.addElement(cx.elt("Frontmatter", 0, end));
        return true;
      },
    },
  ],
};

export const markdownExt = markdown({ base: markdownLanguage, extensions: [Frontmatter] });
