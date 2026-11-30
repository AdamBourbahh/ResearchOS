import { EditorView, WidgetType } from "@codemirror/view";
import { embedTypeOf } from "../lib/links";
import { usePanes } from "../stores/panes";
import { loadEmbed } from "./embeds";
import { renderMath } from "./katex";

export class MathWidget extends WidgetType {
  constructor(readonly body: string, readonly display: boolean, readonly ready: boolean) {
    super();
  }
  eq(o: MathWidget): boolean {
    return o.body === this.body && o.display === this.display && o.ready === this.ready;
  }
  toDOM(): HTMLElement {
    const el = document.createElement("span");
    el.className = this.display ? "cm-math cm-math-display" : "cm-math cm-math-inline";
    if (!renderMath(el, this.body, this.display)) {
      el.classList.add("cm-math-pending");
      el.textContent = this.display ? `$$${this.body}$$` : `$${this.body}$`;
    }
    return el;
  }
}

const EMBED_NOTE: Record<string, string> = {
  chart: "chart embed",
  sota: "SOTA matrix embed",
  hypothesis: "hypothesis embed",
};
const labRoots=new WeakMap<HTMLElement,()=>void>();
const removed=new WeakSet<HTMLElement>();
const measurements=new WeakMap<HTMLElement,ResizeObserver>();

export class EmbedWidget extends WidgetType {
  constructor(readonly target: string, readonly rev: number) {
    super();
  }
  eq(o: EmbedWidget): boolean {
    return o.target === this.target && o.rev === this.rev;
  }
  toDOM(view: EditorView): HTMLElement {
    const el = document.createElement("div");
    const kind = embedTypeOf(this.target);
    if (kind === "chart" || kind === "hypothesis") {
      el.className="cm-embed cm-embed-lab";
      el.contentEditable="false";
      el.textContent="Loading live view…";
      void import("./labEmbeds").then(({mountLabEmbed})=>{
        if(removed.has(el))return;
        el.textContent="";
        labRoots.set(el,mountLabEmbed(el,this.target));
        const observer=new ResizeObserver(()=>view.requestMeasure());
        observer.observe(el);measurements.set(el,observer);
      },()=>{if(!removed.has(el))el.textContent="Could not load the lab view";});
      return el;
    }
    if (kind) {
      el.className = "cm-embed cm-embed-chip";
      const chip = document.createElement("span");
      chip.className = "cm-embed-chip-label";
      chip.textContent = EMBED_NOTE[kind] ?? kind;
      const note = document.createElement("span");
      note.textContent = `${this.target.slice(this.target.indexOf(":") + 1).trim()} · live view arrives with the ${kind === "sota" ? "Literature" : "Lab"} phase`;
      el.append(chip, note);
      return el;
    }
    el.className = "cm-embed cm-embed-note";
    el.textContent = "Loading…";
    void loadEmbed(this.target).then(
      (r) => {
        el.textContent = "";
        if (!r) {
          el.classList.add("cm-embed-missing");
          el.textContent = `No note matches "${this.target}"`;
          return;
        }
        const head = document.createElement("div");
        head.className = "cm-embed-head";
        const title = document.createElement("span");
        title.textContent = r.title;
        const open = document.createElement("button");
        open.type = "button";
        open.textContent = "open";
        open.className = "cm-embed-open";
        open.addEventListener("click", () => void usePanes.getState().openNote(r.id));
        head.append(title, open);
        const body = document.createElement("pre");
        body.textContent = r.preview.lines.join("\n") + (r.preview.truncated ? "\n…" : "");
        el.append(head, body);
      },
      () => {
        el.classList.add("cm-embed-missing");
        el.textContent = "Could not load the embedded note";
      },
    );
    return el;
  }
  destroy(el: HTMLElement): void {
    removed.add(el); measurements.get(el)?.disconnect(); measurements.delete(el);
    const dispose=labRoots.get(el); labRoots.delete(el);
    if(dispose)queueMicrotask(dispose);
  }
}
