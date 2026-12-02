import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FileEntry } from "../../bindings/FileEntry";
import type { InboxItem } from "../../bindings/InboxItem";

const ipc = vi.hoisted(() => ({
  filesList: vi.fn(), filesTags: vi.fn(), inboxList: vi.fn(), inboxCapture: vi.fn(), inboxFileTo: vi.fn(), inboxDiscard: vi.fn(),
}));
vi.mock("../../ipc/files", () => ipc);
vi.mock("../../ipc/notes", () => ({ noteRead: vi.fn(), notesList: vi.fn() }));
vi.mock("../../ipc/planner", () => ({}));
vi.mock("../../ipc/workspace", () => ({ workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(), workspaceCreate: vi.fn(), workspaceOpen: vi.fn(), workspaceForget: vi.fn(), pickFolder: vi.fn(), commandsRegister: vi.fn(), appReady: vi.fn() }));
vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: ({ count }: { count: number }) => ({
    getTotalSize: () => count * 34,
    getVirtualItems: () => Array.from({ length: count }, (_, index) => ({ index, start: index * 34, size: 34 })),
    scrollToIndex: vi.fn(), measure: vi.fn(),
  }),
}));

import { EMPTY_SELECTION } from "../../lib/files/selection";
import { useFiles } from "../../stores/files";
import { useInbox } from "../../stores/inbox";
import { usePanes } from "../../stores/panes";
import { useToasts } from "../../stores/toast";
import { useWorkspace } from "../../stores/workspace";
import { FileToDialog } from "./FileToDialog";
import InboxPane from "./InboxPane";
import { QuickCapture } from "./QuickCapture";

const item = (name: string, over: Partial<InboxItem> = {}): InboxItem => ({ path: name, name, kind: "pdf", source: "file", added: Date.now() - 60_000, tags: [], summary: null, ...over });
const ITEMS = [item("c.pdf"), item("b.pdf"), item("a.pdf")];
const folder = (path: string): FileEntry => ({ path, name: path.slice(path.lastIndexOf("/") + 1), kind: "folder", size: 0, modified: 0, tags: [], children: 0 });
const ws = (id: string, name: string) => ({ id, name, kind: "research" as const, subject: null, root: `C:/${id}`, lastOpened: 1, available: true });

const rows = () => screen.getAllByTestId("inbox-row");

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.inboxList.mockResolvedValue(ITEMS);
  ipc.filesTags.mockResolvedValue([{ tag: "physics", count: 4 }]);
  ipc.filesList.mockImplementation(async (q: { folder: string | null }) => (q.folder === null ? [folder("Papers"), folder("Notes")] : q.folder === "Papers" ? [folder("Papers/2026")] : []));
  ipc.inboxDiscard.mockResolvedValue(undefined);
  localStorage.clear();
  ipc.inboxFileTo.mockImplementation(async (f: { item: string; name: string | null }) => ({ path: `dest/${f.name ?? f.item}`, name: f.name ?? f.item, kind: "pdf", size: 1, modified: 0, tags: [], children: null }));
  useInbox.setState({ items: [], loaded: false, loading: false, dragging: false, captureOpen: false, sel: EMPTY_SELECTION, filing: null, staged: {}, tagging: null });
  useFiles.getState().reset();
  usePanes.getState().reset();
  useToasts.setState({ toasts: [] });
  useWorkspace.setState({ current: { id: "lab" } as never, recents: [ws("lab", "Lab"), ws("course", "Course")] });
});

async function open() {
  const user = userEvent.setup();
  render(<><InboxPane /><FileToDialog /></>);
  await screen.findAllByTestId("inbox-row");
  screen.getByTestId("inbox-list").focus();
  return user;
}

describe("Inbox triage", () => {
  it("lists captured items newest first with kind, summary and age", async () => {
    ipc.inboxList.mockResolvedValue([item("link-1.md", { source: "link", kind: "other", summary: "https://arxiv.org/abs/1" }), ...ITEMS]);
    await open();
    expect(rows()[0]).toHaveTextContent("https://arxiv.org/abs/1");
    expect(within(rows()[0] as HTMLElement).getByRole("img", { name: "Link" })).toBeInTheDocument();
    expect(rows()[1]).toHaveTextContent("c.pdf");
    expect(rows()[1]).toHaveTextContent("1 min ago");
    expect(screen.getByTestId("inbox-count")).toHaveTextContent("4 items");
  });

  it("shows an empty state with the ways to capture", async () => {
    ipc.inboxList.mockResolvedValue([]);
    render(<InboxPane />);
    expect(await screen.findByTestId("inbox-empty")).toHaveTextContent("Ctrl+Shift+I");
  });

  it("j and k move the cursor, f opens File to for the focused item", async () => {
    const user = await open();
    await user.keyboard("jj");
    expect(rows()[2]).toHaveAttribute("aria-selected", "true");
    await user.keyboard("k");
    expect(rows()[1]).toHaveAttribute("aria-selected", "true");
    await user.keyboard("f");
    expect(await screen.findByRole("dialog", { name: "File to" })).toHaveTextContent("File b.pdf");
  });

  it("shift+j extends the selection and File to handles several items", async () => {
    const user = await open();
    await user.keyboard("{Shift>}jj{/Shift}");
    expect(screen.getByTestId("inbox-count")).toHaveTextContent("3 selected");
    await user.keyboard("f");
    expect(await screen.findByRole("dialog", { name: "File to" })).toHaveTextContent("File 3 items");
    expect(screen.queryByTestId("file-to-name")).toBeNull();
  });

  it("Delete sends the focused item to the Recycle Bin and removes it from the list", async () => {
    const user = await open();
    await user.keyboard("j{Delete}");
    await waitFor(() => expect(ipc.inboxDiscard).toHaveBeenCalledWith(["b.pdf"]));
    await waitFor(() => expect(rows()).toHaveLength(2));
    expect(useToasts.getState().toasts.at(-1)?.message).toBe("Moved 1 item to the Recycle Bin");
  });

  it("x toggles items so Delete discards a chosen set", async () => {
    const user = await open();
    await user.keyboard("x");
    await user.keyboard("jj");
    await user.keyboard("{Control>}{ }{/Control}");
    await user.keyboard("{Delete}");
    await waitFor(() => expect(ipc.inboxDiscard).toHaveBeenCalled());
    expect(ipc.inboxDiscard.mock.calls[0]?.[0]).toEqual(expect.arrayContaining(["a.pdf"]));
  });

  it("t stages tags that are merged into the File to payload", async () => {
    const user = await open();
    await user.keyboard("t");
    const tagDialog = await screen.findByRole("dialog", { name: "Inbox tags" });
    await user.type(within(tagDialog).getByRole("combobox", { name: "Tags" }), "physics,");
    await user.click(screen.getByTestId("inbox-tag-done"));
    expect(rows()[0]).toHaveTextContent("#physics");
    await user.keyboard("f");
    await screen.findByTestId("file-to-dialog");
    await user.click(screen.getByTestId("file-to-submit"));
    await waitFor(() => expect(ipc.inboxFileTo).toHaveBeenCalled());
    expect(ipc.inboxFileTo).toHaveBeenCalledWith({ item: "c.pdf", workspace: "lab", folder: "", tags: ["physics"], name: null });
  });

  it("Ctrl+A selects everything", async () => {
    const user = await open();
    await user.keyboard("{Control>}a{/Control}");
    expect(screen.getByTestId("inbox-count")).toHaveTextContent("3 selected");
  });
});

describe("File to dialog", () => {
  it("files into the chosen workspace, folder, tags and new name", async () => {
    const user = await open();
    await user.keyboard("f");
    const dialog = await screen.findByTestId("file-to-dialog");
    expect(screen.getByTestId("file-to-workspace")).toHaveValue("lab");
    expect(within(screen.getByTestId("file-to-workspace")).getAllByRole("option").map((o) => o.textContent)).toEqual(["Lab", "Course"]);
    await user.type(screen.getByTestId("file-to-folder"), "Papers/2026");
    await user.type(within(dialog).getByRole("combobox", { name: "Tags" }), "physics,Thesis,");
    const name = screen.getByTestId("file-to-name");
    await user.clear(name);
    await user.type(name, "lecture 1.pdf");
    await user.click(screen.getByTestId("file-to-submit"));
    await waitFor(() => expect(ipc.inboxFileTo).toHaveBeenCalledWith({
      item: "c.pdf", workspace: "lab", folder: "Papers/2026", tags: ["physics", "thesis"], name: "lecture 1.pdf",
    }));
    await waitFor(() => expect(screen.queryByTestId("file-to-dialog")).toBeNull());
    expect(rows()).toHaveLength(2);
    expect(useToasts.getState().toasts.at(-1)).toMatchObject({ message: "Filed lecture 1.pdf in Papers/2026" });
  });

  it("suggests folders of the open workspace and completes one with Tab", async () => {
    const user = await open();
    await user.keyboard("f");
    await screen.findByTestId("file-to-dialog");
    const field = screen.getByTestId("file-to-folder");
    await user.type(field, "Pa");
    const suggestions = await screen.findAllByTestId("file-to-suggestion");
    expect(suggestions.map((s) => s.textContent)).toEqual(["Papers"]);
    await user.keyboard("{Tab}");
    expect(field).toHaveValue("Papers/");
    expect((await screen.findAllByTestId("file-to-suggestion")).map((s) => s.textContent)).toEqual(["Papers/2026"]);
  });

  it("lists recent folders first when the field is empty and does not read other workspaces", async () => {
    localStorage.setItem("researchos.inbox.recentFolders", JSON.stringify({ lab: ["Notes/Physics"], course: ["Slides"] }));
    const user = await open();
    await user.keyboard("f");
    await screen.findByTestId("file-to-dialog");
    expect((await screen.findAllByTestId("file-to-suggestion"))[0]).toHaveTextContent("Notes/Physics");
    await user.selectOptions(screen.getByTestId("file-to-workspace"), "course");
    expect((await screen.findAllByTestId("file-to-suggestion")).map((s) => s.textContent)).toEqual(["Slidesrecent"]);
    localStorage.clear();
  });

  it("Escape closes without filing", async () => {
    const user = await open();
    await user.keyboard("f");
    await screen.findByTestId("file-to-dialog");
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByTestId("file-to-dialog")).toBeNull());
    expect(ipc.inboxFileTo).not.toHaveBeenCalled();
  });

  it("explains when there is no workspace to file into", async () => {
    useWorkspace.setState({ current: null, recents: [] });
    const user = await open();
    await user.keyboard("f");
    expect(await screen.findByRole("alert")).toHaveTextContent("No workspace to file into");
    expect(screen.getByTestId("file-to-submit")).toBeDisabled();
  });
});

describe("Inbox capture", () => {
  it("detects a link in the pane field and sends it", async () => {
    ipc.inboxCapture.mockResolvedValue([item("link-9.md", { source: "link", kind: "other", summary: "https://example.com/x" })]);
    const user = await open();
    const input = screen.getByTestId("inbox-capture-input");
    await user.type(input, "https://example.com/x");
    expect(screen.getByTestId("inbox-capture-kind")).toHaveTextContent("Link");
    await user.keyboard("{Enter}");
    await waitFor(() => expect(ipc.inboxCapture).toHaveBeenCalledWith({ type: "link", url: "https://example.com/x", title: null }));
    await waitFor(() => expect(input).toHaveValue(""));
    expect(rows()[0]).toHaveTextContent("https://example.com/x");
    expect(useToasts.getState().toasts.at(-1)?.action?.label).toBe("Open Inbox");
  });

  it("plain text is captured as text and Shift+Enter adds a line", async () => {
    ipc.inboxCapture.mockResolvedValue([item("note-1.md", { source: "text", kind: "text", summary: "buy graph paper" })]);
    const user = await open();
    await user.type(screen.getByTestId("inbox-capture-input"), "buy graph paper{Shift>}{Enter}{/Shift}more");
    expect(screen.getByTestId("inbox-capture-kind")).toHaveTextContent("Text");
    await user.click(screen.getByTestId("inbox-capture-submit"));
    await waitFor(() => expect(ipc.inboxCapture).toHaveBeenCalledWith({ type: "text", text: "buy graph paper\nmore" }));
  });

  it("the global quick capture sends one line and closes", async () => {
    ipc.inboxCapture.mockResolvedValue([item("note-2.md", { source: "text", kind: "text", summary: "idea" })]);
    const user = userEvent.setup();
    render(<QuickCapture />);
    expect(screen.queryByTestId("quick-capture-input")).toBeNull();
    useInbox.getState().setCaptureOpen(true);
    const input = await screen.findByTestId("quick-capture-input");
    expect(input).toHaveFocus();
    await user.type(input, "idea{Enter}");
    await waitFor(() => expect(ipc.inboxCapture).toHaveBeenCalledWith({ type: "text", text: "idea" }));
    await waitFor(() => expect(screen.queryByTestId("quick-capture-input")).toBeNull());
  });

  it("quick capture ignores empty input and closes on Escape", async () => {
    const user = userEvent.setup();
    render(<QuickCapture />);
    useInbox.getState().setCaptureOpen(true);
    await user.type(await screen.findByTestId("quick-capture-input"), "   {Enter}");
    expect(ipc.inboxCapture).not.toHaveBeenCalled();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(useInbox.getState().captureOpen).toBe(false));
  });

  it("a file drop announces itself and can open the Inbox", async () => {
    ipc.inboxCapture.mockResolvedValue([item("dropped.pdf"), item("dropped2.pdf")]);
    await useInbox.getState().capture({ type: "files", paths: ["C:\\a.pdf", "C:\\b.pdf"] }, { announce: true });
    const toast = useToasts.getState().toasts.at(-1);
    expect(toast?.message).toBe("Added 2 items to the Inbox");
    toast?.action?.run();
    expect(JSON.stringify(usePanes.getState().root)).toContain('"inbox"');
  });
});
