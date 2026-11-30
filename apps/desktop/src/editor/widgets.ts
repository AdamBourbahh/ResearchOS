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

const widgetRoots=new WeakMap<HTMLElement,()=>void>();
const removed=new WeakSet<HTMLElement>();
const measurements=new WeakMap<HTMLElement,ResizeObserver>();

/** Load a note transclusion into `el`; existing content stays until the new content arrives. */
function fillNote(el: HTMLElement, target: string): void {
  const token = (fillTokens.get(el) ?? 0) + 1;
  fillTokens.set(el, token);
  const current = () => fillTokens.get(el) === token && !removed.has(el);
  void loadEmbed(target).then(
    (r) => {
      if (!current()) return;
      el.classList.remove("cm-embed-missing");
      if (!r) {
        el.classList.add("cm-embed-missing");
        el.replaceChildren(`No note matches "${target}"`);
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
      el.replaceChildren(head, body);
    },
    () => {
      if (!current()) return;
      el.classList.add("cm-embed-missing");
      el.replaceChildren("Could not load the embedded note");
    },
  );
}
const fillTokens = new WeakMap<HTMLElement, number>();

export class EmbedWidget extends WidgetType {
  constructor(readonly target: string, readonly rev: number) {
    super();
  }
  // Lab embeds subscribe to entity changes themselves: rebuilding them on every autosave would
  // destroy uPlot, lose zoom and flash "Loading live view…". Note transclusions refresh via updateDOM.
  eq(o: EmbedWidget): boolean {
    return o.target === this.target && (embedTypeOf(this.target) !== null || o.rev === this.rev);
  }
  updateDOM(dom: HTMLElement): boolean {
    if (!dom.classList.contains("cm-embed-note")) return false;
    fillNote(dom, this.target);
    return true;
  }
  toDOM(view: EditorView): HTMLElement {
    const el = document.createElement("div");
    const kind = embedTypeOf(this.target);
    if (kind) {
      el.className="cm-embed cm-embed-lab";
      el.contentEditable="false";
      el.textContent="Loading live view…";
      const load = kind === "sota" ? import("./sotaEmbed").then((m) => m.mountSotaEmbed) : import("./labEmbeds").then((m) => m.mountLabEmbed);
      void load.then((mount)=>{
        if(removed.has(el))return;
        el.textContent="";
        widgetRoots.set(el,mount(el,this.target));
        const observer=new ResizeObserver(()=>view.requestMeasure());
        observer.observe(el);measurements.set(el,observer);
      },()=>{if(!removed.has(el))el.textContent="Could not load the live view";});
      return el;
    }
    el.className = "cm-embed cm-embed-note";
    el.textContent = "Loading…";
    fillNote(el, this.target);
    return el;
  }
  destroy(el: HTMLElement): void {
    removed.add(el); measurements.get(el)?.disconnect(); measurements.delete(el);
    const dispose=widgetRoots.get(el); widgetRoots.delete(el);
    if(dispose)queueMicrotask(dispose);
  }
}
