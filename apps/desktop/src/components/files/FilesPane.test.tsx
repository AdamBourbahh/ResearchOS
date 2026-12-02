import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FileEntry } from "../../bindings/FileEntry";
import type { FilePreview } from "../../bindings/FilePreview";

const ipc = vi.hoisted(() => ({
  filesList: vi.fn(), filesPreview: vi.fn(), filesOp: vi.fn(), filesTagsSet: vi.fn(), filesTags: vi.fn(), filesDuplicates: vi.fn(),
  filesReveal: vi.fn(), filesOpenExternal: vi.fn(),
}));
vi.mock("../../ipc/files", () => ipc);
vi.mock("../../ipc/notes", () => ({ noteRead: vi.fn(), notesList: vi.fn() }));
vi.mock("../../ipc/planner", () => ({}));
const data = vi.hoisted(() => ({ queryNoteViews: vi.fn() }));
vi.mock("../../ipc/data", () => data);
vi.mock("../literature/PdfReader", () => ({ default: ({ path }: { path?: string }) => <div data-testid="pdf-reader">{path}</div> }));
vi.mock("../../ipc/workspace", () => ({ workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(), workspaceCreate: vi.fn(), workspaceOpen: vi.fn(), workspaceForget: vi.fn(), pickFolder: vi.fn(), commandsRegister: vi.fn(), appReady: vi.fn() }));
vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: ({ count }: { count: number }) => ({
    getTotalSize: () => count * 28,
    getVirtualItems: () => Array.from({ length: count }, (_, index) => ({ index, start: index * 28, size: 28 })),
    scrollToIndex: vi.fn(), measure: vi.fn(),
  }),
}));

import { useFiles } from "../../stores/files";
import { usePanes } from "../../stores/panes";
import { useToasts } from "../../stores/toast";
import FilesPane from "./FilesPane";

const file = (path: string, kind: FileEntry["kind"] = "text", over: Partial<FileEntry> = {}): FileEntry => ({
  path, name: path.slice(path.lastIndexOf("/") + 1), kind, size: 2048, modified: Date.UTC(2026, 11, 1, 12, 0), tags: [], children: kind === "folder" ? 0 : null, ...over,
});
const ROOT = [file("papers", "folder", { children: 3 }), file("notes.md", "note"), file("readme.txt"), file("data.csv", "csv"), file("pic.png", "image")];
const PREVIEWS: Record<string, FilePreview> = {
  "readme.txt": { type: "text", text: "hello preview", truncated: false, language: null },
  "notes.md": { type: "text", text: "# Title", truncated: false, language: "markdown" },
  "pic.png": { type: "image", path: "pic.png", width: 8, height: 6 },
  "data.csv": { type: "csv", path: "data.csv" },
};

const listbox = () => screen.getByTestId("files-list");
const row = (name: string) => screen.getAllByTestId("file-row").find((r) => r.dataset.path === name) as HTMLElement;

beforeEach(() => {
  useFiles.getState().setView("list");
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.filesList.mockImplementation(async (q: { kinds: string[]; folder: string | null }) => (q.kinds.includes("folder") ? ROOT.filter((e) => e.kind === "folder") : ROOT));
  ipc.filesPreview.mockImplementation(async (p: string) => PREVIEWS[p] ?? { type: "unsupported", kind: "other" });
  ipc.filesTags.mockResolvedValue([{ tag: "thesis", count: 2 }]);
  ipc.filesOp.mockResolvedValue({ paths: [], relinked: [] });
  ipc.filesOpenExternal.mockResolvedValue(undefined);
  ipc.filesReveal.mockResolvedValue(undefined);
  usePanes.getState().reset();
  useToasts.setState({ toasts: [] });
  useFiles.getState().reset();
});

async function open() {
  const user = userEvent.setup();
  render(<FilesPane />);
  await screen.findAllByTestId("file-row");
  return user;
}

describe("Files pane", () => {
  it("shows the folder's notes as a table or a Kanban board by front matter", async () => {
    data.queryNoteViews.mockResolvedValue({
      fields: ["status"], total: 1,
      rows: [{ id: "lectures/w3", title: "Week 3", path: "lectures/w3.md", fields: { status: "todo" } }],
    });
    useFiles.setState({ folder: "lectures" });
    render(<FilesPane />);
    fireEvent.click(await screen.findByTestId("files-view-table"));
    await waitFor(() => expect(data.queryNoteViews).toHaveBeenCalledWith(expect.objectContaining({ folder: "lectures" })));
    await waitFor(() => expect(screen.getByText("Week 3")).toBeInTheDocument(), { timeout: 5000 });
    expect(screen.queryByRole("combobox", { name: "Notes folder" })).toBeNull();
    fireEvent.click(screen.getByTestId("files-view-board"));
    await waitFor(() => expect(data.queryNoteViews).toHaveBeenLastCalledWith(expect.objectContaining({ folder: "lectures", sortField: "status" })));
  });

  it("lists the workspace root with kind, size and tabular modified date", async () => {
    await open();
    expect(screen.getAllByTestId("file-row")).toHaveLength(5);
    const r = row("readme.txt");
    expect(within(r).getByRole("img", { name: "Text" })).toBeInTheDocument();
    expect(r).toHaveTextContent("2 KiB");
    expect(r).toHaveTextContent("2026-12-01");
    expect(screen.getByTestId("files-status")).toHaveTextContent("5 items");
    expect(screen.getByTestId("files-trash")).toBeDisabled();
  });

  it("selects with click, shift-click and ctrl-click and reports the selection", async () => {
    const user = await open();
    await user.click(row("notes.md"));
    await user.keyboard("{Shift>}");
    await user.click(row("data.csv"));
    await user.keyboard("{/Shift}");
    expect(screen.getByTestId("files-status")).toHaveTextContent("3 selected");
    await user.keyboard("{Control>}");
    await user.click(row("readme.txt"));
    await user.keyboard("{/Control}");
    expect(screen.getByTestId("files-status")).toHaveTextContent("2 selected");
    expect(screen.getByTestId("files-rename")).toBeDisabled();
    expect(screen.getByTestId("files-move")).toBeEnabled();
  });

  it("moves the selection with the arrow keys", async () => {
    const user = await open();
    await user.click(row("papers"));
    await user.keyboard("{ArrowDown}{ArrowDown}");
    expect(row("readme.txt")).toHaveAttribute("aria-selected", "true");
    expect(row("papers")).toHaveAttribute("aria-selected", "false");
  });

  it("F2 renames through a dialog", async () => {
    const user = await open();
    await user.click(row("readme.txt"));
    await user.keyboard("{F2}");
    const input = await screen.findByTestId("name-dialog-input");
    expect(input).toHaveValue("readme.txt");
    await user.clear(input);
    await user.type(input, "intro.txt");
    await user.click(screen.getByTestId("name-dialog-submit"));
    await waitFor(() => expect(ipc.filesOp).toHaveBeenCalledWith({ type: "rename", path: "readme.txt", name: "intro.txt" }));
  });

  it("Delete moves the selection to the Recycle Bin with a restore hint", async () => {
    const user = await open();
    await user.click(row("pic.png"));
    await user.keyboard("{Delete}");
    await waitFor(() => expect(ipc.filesOp).toHaveBeenCalledWith({ type: "trash", paths: ["pic.png"] }));
    await waitFor(() => expect(useToasts.getState().toasts.at(-1)?.message).toContain("Restore from Recycle Bin in Explorer"));
  });

  it("New folder prompts for a name and creates it in the current folder", async () => {
    const user = await open();
    await user.click(screen.getByTestId("files-new-folder"));
    await user.type(await screen.findByTestId("name-dialog-input"), "figures");
    await user.click(screen.getByTestId("name-dialog-submit"));
    await waitFor(() => expect(ipc.filesOp).toHaveBeenCalledWith({ type: "newFolder", parent: null, name: "figures" }));
  });

  it("Move to… picks a destination folder and offers Undo", async () => {
    ipc.filesOp.mockResolvedValue({ paths: ["papers/readme.txt"], relinked: [] });
    const user = await open();
    await user.click(row("readme.txt"));
    await user.click(screen.getByTestId("files-move"));
    const dialog = await screen.findByRole("dialog", { name: /Move readme.txt/ });
    await user.dblClick(await within(dialog).findByRole("option", { name: /papers/ }));
    expect(screen.getByTestId("folder-picker-destination")).toHaveTextContent("papers");
    await user.click(screen.getByTestId("folder-picker-confirm"));
    await waitFor(() => expect(ipc.filesOp).toHaveBeenCalledWith({ type: "move", paths: ["readme.txt"], target: "papers" }));
    await waitFor(() => expect(useToasts.getState().toasts.at(-1)?.action?.label).toBe("Undo"));
  });

  it("Copy to… issues a copy", async () => {
    const user = await open();
    await user.click(row("notes.md"));
    await user.keyboard("{F5}");
    const dialog = await screen.findByRole("dialog", { name: /Copy notes.md/ });
    await user.dblClick(await within(dialog).findByRole("option", { name: /papers/ }));
    await user.click(screen.getByTestId("folder-picker-confirm"));
    await waitFor(() => expect(ipc.filesOp).toHaveBeenCalledWith({ type: "copy", paths: ["notes.md"], target: "papers" }));
  });

  it("the context menu follows the selection and opens the tag editor", async () => {
    const user = await open();
    await user.pointer({ keys: "[MouseRight]", target: row("readme.txt") });
    const menu = await screen.findByRole("menu", { name: "File actions" });
    expect(within(menu).getAllByRole("menuitem").map((m) => m.dataset.testid)).toEqual(
      ["menu-open", "menu-openExternal", "menu-reveal", "menu-rename", "menu-syncNotebook", "menu-move", "menu-copy", "menu-tags", "menu-trash"],
    );
    await user.click(within(menu).getByTestId("menu-tags"));
    const tags = await screen.findByRole("dialog", { name: "Tags" });
    await user.type(within(tags).getByRole("combobox", { name: "Tags" }), "thesis,");
    ipc.filesTagsSet.mockResolvedValue({ ...file("readme.txt"), tags: ["thesis"] });
    await user.click(screen.getByTestId("tags-dialog-save"));
    await waitFor(() => expect(ipc.filesTagsSet).toHaveBeenCalledWith("readme.txt", ["thesis"]));
  });

  it("right-clicking empty space offers only New folder", async () => {
    const user = await open();
    await user.pointer({ keys: "[MouseRight]", target: listbox() });
    const menu = await screen.findByRole("menu", { name: "File actions" });
    expect(within(menu).getAllByRole("menuitem").map((m) => m.dataset.testid)).toEqual(["menu-newFolder"]);
    await user.click(within(menu).getByTestId("menu-newFolder"));
    expect(await screen.findByTestId("name-dialog-input")).toBeInTheDocument();
  });

  it("dragging a file onto a folder moves it there", async () => {
    ipc.filesOp.mockResolvedValue({ paths: ["papers/notes.md"], relinked: [] });
    await open();
    fireEvent.pointerDown(row("notes.md"), { button: 0, clientX: 5, clientY: 5 });
    fireEvent.pointerMove(row("papers"), { clientX: 40, clientY: 40 });
    fireEvent.pointerUp(row("papers"), { clientX: 40, clientY: 40 });
    await waitFor(() => expect(ipc.filesOp).toHaveBeenCalledWith({ type: "move", paths: ["notes.md"], target: "papers" }));
  });

  it("dropping on the folder a file already lives in does nothing", async () => {
    await open();
    const [crumb] = screen.getAllByTestId("files-crumb");
    fireEvent.pointerDown(row("notes.md"), { button: 0, clientX: 5, clientY: 5 });
    fireEvent.pointerMove(crumb as HTMLElement, { clientX: 40, clientY: 40 });
    fireEvent.pointerUp(crumb as HTMLElement, { clientX: 40, clientY: 40 });
    expect(ipc.filesOp).not.toHaveBeenCalled();
  });

  it("filters by kind and tag in the listing query", async () => {
    const user = await open();
    await user.click(screen.getByTestId("files-filter-toggle"));
    await user.click(screen.getByTestId("files-kind-csv"));
    await waitFor(() => expect(ipc.filesList).toHaveBeenCalledWith({ folder: null, tags: [], kinds: ["csv"], showHidden: false }));
    await user.click(await screen.findByTestId("files-tag-thesis"));
    await waitFor(() => expect(ipc.filesList).toHaveBeenCalledWith({ folder: null, tags: ["thesis"], kinds: ["csv"], showHidden: false }));
  });

  it("toggles between list and grid", async () => {
    const user = await open();
    await user.click(screen.getByTestId("files-view-grid"));
    expect(screen.getByTestId("files-view-grid")).toHaveAttribute("aria-pressed", "true");
    expect(listbox()).toBeInTheDocument();
    expect(screen.getAllByTestId("file-row")).toHaveLength(5);
  });

  it("shows duplicate groups with keep and trash actions", async () => {
    ipc.filesDuplicates.mockResolvedValue([{ hash: "abcdef0123456789", size: 4096, paths: ["a/x.pdf", "b/x.pdf"] }]);
    const user = await open();
    await user.click(screen.getByTestId("files-duplicates"));
    expect(await screen.findByText("2 copies")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Keep a/x.pdf and trash the others" }));
    await waitFor(() => expect(ipc.filesOp).toHaveBeenCalledWith({ type: "trash", paths: ["b/x.pdf"] }));
  });

  it("reveals a search hit by selecting it in its folder", async () => {
    ipc.filesList.mockImplementation(async (q: { kinds: string[]; folder: string | null }) => (q.kinds.includes("folder") ? [] : q.folder === "papers" ? [file("papers/a.pdf", "pdf"), file("papers/b.pdf", "pdf")] : ROOT));
    render(<FilesPane />);
    await useFiles.getState().reveal("papers/b.pdf");
    await waitFor(() => expect(screen.getByTestId("files-breadcrumb")).toHaveTextContent("papers"));
    await waitFor(() => expect(row("papers/b.pdf")).toHaveAttribute("aria-selected", "true"));
  });
});

describe("Files preview panel", () => {
  async function preview(name: string) {
    const user = await open();
    await user.click(row(name));
    return screen.findByRole("complementary", { name: "Preview" });
  }

  it("text renders monospace, capped text", async () => {
    const panel = await preview("readme.txt");
    expect(await within(panel).findByLabelText("Text preview")).toHaveTextContent("hello preview");
    expect(within(panel).getByRole("button", { name: "Open with default app" })).toBeInTheDocument();
  });

  it("Markdown renders, shows its source on demand and offers Open as note", async () => {
    const panel = await preview("notes.md");
    const doc = await within(panel).findByRole("article", { name: "Rendered document" });
    expect(await within(doc).findByText("Title")).toBeInTheDocument();
    expect(within(panel).getByRole("button", { name: "Open as note" })).toBeInTheDocument();
    fireEvent.click(within(panel).getByRole("button", { name: "Source" }));
    expect(within(panel).getByLabelText("Text preview")).toHaveTextContent("# Title");
  });

  it("LaTeX files open as a rendered reading view", async () => {
    ipc.filesList.mockImplementation(async (q: { kinds: string[] }) => (q.kinds.includes("folder") ? [] : [file("paper.tex", "code")]));
    ipc.filesPreview.mockResolvedValue({ type: "text", text: "\\section{Method}\nWe use \\emph{attention}.", truncated: false, language: "latex" });
    const user = userEvent.setup();
    render(<FilesPane />);
    await user.click((await screen.findAllByTestId("file-row"))[0] as HTMLElement);
    const panel = await screen.findByRole("complementary", { name: "Preview" });
    const doc = await within(panel).findByRole("article", { name: "Rendered document" });
    expect(await within(doc).findByText("Method")).toBeInTheDocument();
    expect(within(doc).getByText("attention").tagName).toBe("EM");
    expect(within(panel).getByText("Approximate reading view")).toBeInTheDocument();
  });

  it("images get a zoom toolbar", async () => {
    const panel = await preview("pic.png");
    expect(await within(panel).findByRole("img", { name: "pic.png" })).toHaveAttribute("src", "wsfile://localhost/pic.png");
    expect(within(panel).getByRole("toolbar", { name: "Image zoom" })).toBeInTheDocument();
  });

  it("unsupported files fall back to metadata and Open externally", async () => {
    ipc.filesList.mockImplementation(async (q: { kinds: string[] }) => (q.kinds.includes("folder") ? [] : [file("blob.bin", "other")]));
    const user = userEvent.setup();
    render(<FilesPane />);
    await user.click((await screen.findAllByTestId("file-row"))[0] as HTMLElement);
    const panel = await screen.findByRole("complementary", { name: "Preview" });
    await user.click(await within(panel).findByRole("button", { name: "Open externally" }));
    expect(ipc.filesOpenExternal).toHaveBeenCalledWith("blob.bin");
  });

  it("a PDF outside the library renders in the built-in reader by path", async () => {
    ipc.filesList.mockImplementation(async (q: { kinds: string[] }) => (q.kinds.includes("folder") ? [] : [file("scan.pdf", "pdf")]));
    ipc.filesPreview.mockResolvedValue({ type: "pdf", path: "scan.pdf", pages: 3 });
    const user = userEvent.setup();
    render(<FilesPane />);
    await user.click((await screen.findAllByTestId("file-row"))[0] as HTMLElement);
    const panel = await screen.findByRole("complementary", { name: "Preview" });
    expect(await within(panel).findByTestId("pdf-reader")).toHaveTextContent("scan.pdf");
    expect(within(panel).queryByRole("button", { name: /Open in reader/ })).toBeNull();
  });

  it("archives list their entries and binaries show a hex dump", async () => {
    ipc.filesList.mockImplementation(async (q: { kinds: string[] }) => (q.kinds.includes("folder") ? [] : [file("data.zip", "archive"), file("blob.bin", "other")]));
    ipc.filesPreview.mockImplementation(async (p: string) => (p === "data.zip"
      ? { type: "archive", entries: [{ name: "src/", size: 0, directory: true }, { name: "src/main.rs", size: 2048, directory: false }], total: 700 }
      : { type: "hex", text: "00000000  de ad be ef", truncated: false }));
    const user = userEvent.setup();
    render(<FilesPane />);
    await user.click(await waitFor(() => row("data.zip")));
    let panel = await screen.findByRole("complementary", { name: "Preview" });
    const list = await within(panel).findByRole("list", { name: "Archive contents" });
    expect(within(list).getAllByRole("listitem").map((li) => li.textContent)).toEqual(["src/", "src/main.rs2 KiB"]);
    expect(within(panel).getByText("First 2 of 700 entries")).toBeInTheDocument();
    await user.click(row("blob.bin"));
    panel = await screen.findByRole("complementary", { name: "Preview" });
    expect(await within(panel).findByLabelText("Hex preview")).toHaveTextContent("de ad be ef");
  });

  it("Jupyter notebooks show rendered Markdown, code with its count and safe outputs", async () => {
    ipc.filesList.mockImplementation(async (q: { kinds: string[] }) => (q.kinds.includes("folder") ? [] : [file("lab.ipynb", "code")]));
    ipc.filesPreview.mockResolvedValue({
      type: "notebook", language: "python", truncated: false, cells: [
        { kind: "markdown", source: "## Results", executionCount: null, outputs: [] },
        { kind: "code", source: "print(loss)", executionCount: 7, outputs: [
          { type: "text", text: "0.12", stream: "stdout" },
          { type: "image", url: "data:image/png;base64,AA" },
          { type: "error", name: "ValueError", value: "bad shape", traceback: "Traceback…" },
        ] },
      ],
    });
    const user = userEvent.setup();
    render(<FilesPane />);
    await user.click((await screen.findAllByTestId("file-row"))[0] as HTMLElement);
    const panel = await screen.findByRole("complementary", { name: "Preview" });
    expect(await within(panel).findByText("Results")).toBeInTheDocument();
    expect(within(panel).getByText("[7]")).toBeInTheDocument();
    expect(within(panel).getByText("print(loss)")).toBeInTheDocument();
    expect(within(panel).getByText("0.12")).toBeInTheDocument();
    expect(within(panel).getByRole("img", { name: "Cell output" })).toHaveAttribute("src", "data:image/png;base64,AA");
    expect(within(panel).getByRole("alert")).toHaveTextContent("ValueError: bad shape");
  });

  it("opening a non-note file shows it in the file viewer pane", async () => {
    const user = await open();
    await user.click(row("pic.png"));
    await user.keyboard("{Enter}");
    const s = usePanes.getState();
    const contents: unknown[] = [];
    const walk = (n: typeof s.root): void => (n.type === "leaf" ? void contents.push(n.content) : (walk(n.a), walk(n.b)));
    walk(s.root);
    expect(contents).toContainEqual({ kind: "file", path: "pic.png", fileKind: "image" });
  });

  it("a library PDF opens in the existing reader", async () => {
    ipc.filesList.mockImplementation(async (q: { kinds: string[] }) => (q.kinds.includes("folder") ? [] : [file("library/pdf/smith24.pdf", "pdf")]));
    ipc.filesPreview.mockResolvedValue({ type: "pdf", path: "library/pdf/smith24.pdf", pages: 9 });
    const user = userEvent.setup();
    render(<FilesPane />);
    await user.click((await screen.findAllByTestId("file-row"))[0] as HTMLElement);
    const panel = await screen.findByRole("complementary", { name: "Preview" });
    await user.click(await within(panel).findByRole("button", { name: "Open in reader with highlights" }));
    const s = usePanes.getState();
    const kinds: string[] = [];
    const walk = (n: typeof s.root): void => (n.type === "leaf" ? void kinds.push(JSON.stringify(n.content)) : (walk(n.a), walk(n.b)));
    walk(s.root);
    expect(kinds.join()).toContain("smith24");
  });
});
