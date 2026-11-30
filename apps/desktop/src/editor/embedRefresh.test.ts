import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { expect, it, vi } from "vitest";

const mounts = vi.hoisted(() => ({ mount: vi.fn(), dispose: vi.fn() }));
vi.mock("./labEmbeds", () => ({
  mountLabEmbed: (el: HTMLElement, t: string) => {
    mounts.mount(t);
    el.textContent = "chart";
    return mounts.dispose;
  },
}));
const loadEmbed = vi.hoisted(() => vi.fn());
vi.mock("./embeds", () => ({ loadEmbed }));
import { livePreview, refreshEmbeds } from "./livePreview";
import { markdownExt } from "./markdown";
import { EmbedWidget } from "./widgets";

vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
const tick =() => new Promise((r) => setTimeout(r, 20));
function mountView(doc: string): EditorView {
  const parent = document.createElement("div");
  document.body.append(parent);
  return new EditorView({ parent, state: EditorState.create({ doc, extensions: [markdownExt, livePreview] }) });
}

it("EmbedWidget.eq ignores rev for lab embeds but not for note transclusions", () => {
  expect(new EmbedWidget("chart:a.csv|loss", 1).eq(new EmbedWidget("chart:a.csv|loss", 2))).toBe(true);
  expect(new EmbedWidget("hypothesis:H-01", 1).eq(new EmbedWidget("hypothesis:H-01", 5))).toBe(true);
  expect(new EmbedWidget("chart:a.csv|loss", 1).eq(new EmbedWidget("chart:b.csv|loss", 1))).toBe(false);
  expect(new EmbedWidget("note", 1).eq(new EmbedWidget("note", 2))).toBe(false);
  expect(new EmbedWidget("note", 1).eq(new EmbedWidget("note", 1))).toBe(true);
});

it("autosave/index refresh does not remount a chart embed", async () => {
  const view = mountView("![[chart:a.csv|loss]]\n\ntext\n");
  await tick();
  expect(mounts.mount).toHaveBeenCalledTimes(1);
  view.dispatch({ effects: refreshEmbeds.of(null) });
  view.dispatch({ effects: refreshEmbeds.of(null) });
  await tick();
  expect(mounts.mount).toHaveBeenCalledTimes(1);
  expect(mounts.dispose).not.toHaveBeenCalled();
  view.destroy();
});

it("note transclusions refresh in place without a loading flash", async () => {
  loadEmbed.mockResolvedValueOnce({ id: "n", title: "One", preview: { lines: ["a"], truncated: false } });
  const view = mountView("![[note]]\n\ntext\n");
  await tick();
  const el = view.dom.querySelector<HTMLElement>(".cm-embed-note")!;
  expect(el.textContent).toContain("One");
  let release!: (v: unknown) => void;
  loadEmbed.mockReturnValueOnce(new Promise((r) => (release = r)));
  view.dispatch({ effects: refreshEmbeds.of(null) });
  await tick();
  const same = view.dom.querySelector<HTMLElement>(".cm-embed-note")!;
  expect(same).toBe(el);
  expect(same.textContent).toContain("One");
  expect(same.textContent).not.toContain("Loading");
  release({ id: "n", title: "Two", preview: { lines: ["b"], truncated: false } });
  await tick();
  expect(same.textContent).toContain("Two");
  view.destroy();
});
