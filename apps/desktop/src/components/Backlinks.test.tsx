import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Backlink } from "../bindings/Backlink";
import type { UnlinkedMention } from "../bindings/UnlinkedMention";

const linksBacklinks = vi.hoisted(() => vi.fn());
const linksUnlinked = vi.hoisted(() => vi.fn());
const noteRead = vi.hoisted(() => vi.fn());
vi.mock("../ipc/links", () => ({ linksBacklinks, linksUnlinked, completeLinks: vi.fn() }));
vi.mock("../ipc/notes", () => ({ noteRead, notesList: vi.fn() }));

import { emitApp } from "../lib/bus";
import { usePanes } from "../stores/panes";
import { useSubjects } from "../stores/subjects";
import { useWorkspace } from "../stores/workspace";
import { Backlinks, buildRows } from "./Backlinks";

const LINKED: Backlink[] = [
  { source: "lab/alpha", sourceTitle: "Alpha", kind: "wikilink", line: 3, context: "see [[Target]] for details", workspace: null },
  { source: "lab/alpha", sourceTitle: "Alpha", kind: "wikilink", line: 9, context: "again [[Target|alias]]", workspace: null },
  { source: "lab/beta", sourceTitle: "Beta", kind: "wikilink", line: 1, context: "[[Other]] and [[Target]]", workspace: null },
];
const UNLINKED: UnlinkedMention[] = [{ source: "lab/gamma", sourceTitle: "Gamma", line: 12, matched: "target", context: "the target idea" }];

describe("Backlinks", () => {
  beforeEach(() => {
    linksBacklinks.mockReset().mockResolvedValue(LINKED);
    linksUnlinked.mockReset().mockResolvedValue(UNLINKED);
    noteRead.mockReset().mockImplementation(async (id: string) => ({ id, title: id, path: `${id}.md`, text: "x", mtime: 1 }));
    usePanes.getState().reset();
  });

  it("shows counts and groups linked mentions by source note", async () => {
    render(<Backlinks noteId="notes/target" title="Target" />);
    expect(await screen.findByText("3 linked")).toBeInTheDocument();
    expect(screen.getByText("1 unlinked")).toBeInTheDocument();
    expect(screen.getByText("Linked mentions")).toBeInTheDocument();
    expect(screen.getByText("Unlinked mentions")).toBeInTheDocument();
    // Alpha has two rows under one source heading
    expect(screen.getAllByText("Alpha")).toHaveLength(1);
    expect(screen.getByText("Beta")).toBeInTheDocument();
    expect(screen.getByText("Gamma")).toBeInTheDocument();
  });

  it("highlights the link that points at this note and the unlinked match", async () => {
    render(<Backlinks noteId="notes/target" title="Target" />);
    await screen.findByText("3 linked");
    const marks = [...document.querySelectorAll("mark")].map((m) => m.textContent);
    expect(marks).toEqual(["[[Target]]", "[[Target|alias]]", "[[Target]]", "target"]);
  });

  it("clicking a row opens the source in the focused pane and asks the editor to scroll to the line", async () => {
    const user = userEvent.setup();
    render(<Backlinks noteId="notes/target" title="Target" />);
    await screen.findByText("3 linked");
    await user.click(screen.getByText("again", { exact: false }));
    await waitFor(() => expect(noteRead).toHaveBeenCalledWith("lab/alpha"));
    const s = usePanes.getState();
    expect(s.root.type === "leaf" && s.root.content).toEqual({ kind: "note", id: "lab/alpha" });
    expect(s.reveal).toMatchObject({ noteId: "lab/alpha", at: 9 });
  });

  it("labels a backlink from another subject and keeps it apart from a same-named local source", async () => {
    useWorkspace.setState({ recents: [{ id: "physics-1", name: "Physics", kind: "course", subject: "Physics", root: "/lib/Physics", lastOpened: 0, available: true }] });
    useSubjects.setState({ subjects: [{ name: "Physics", color: "#5db5e8" }], groups: [], loaded: true });
    linksBacklinks.mockResolvedValue([
      ...LINKED,
      { source: "lab/alpha", sourceTitle: "Alpha", kind: "wikilink", line: 2, context: "see [[Algebra:Target]]", workspace: "physics-1" },
    ]);
    render(<Backlinks noteId="notes/target" title="Target" />);
    expect(await screen.findByText("4 linked")).toBeInTheDocument();
    expect(screen.getAllByText("Alpha")).toHaveLength(2);
    expect(screen.getByText("Physics")).toBeInTheDocument();
    expect([...document.querySelectorAll("mark")].map((m) => m.textContent)).toContain("[[Algebra:Target]]");
  });

  it("refreshes after index events and own saves, ignoring stale responses", async () => {
    render(<Backlinks noteId="notes/target" title="Target" />);
    await screen.findByText("3 linked");
    let release!: (v: Backlink[]) => void;
    linksBacklinks.mockReset().mockImplementationOnce(() => new Promise<Backlink[]>((r) => (release = r)));
    linksBacklinks.mockImplementation(async () => LINKED.slice(0, 1));
    act(() => emitApp({ type: "index", paths: ["x.md"] }));
    await waitFor(() => expect(linksBacklinks).toHaveBeenCalledTimes(1));
    act(() => emitApp({ type: "saved", id: "notes/target" }));
    await screen.findByText("1 linked");
    act(() => release(LINKED)); // late answer of the superseded request
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.getByText("1 linked")).toBeInTheDocument();
  });

  it("shows empty states", async () => {
    linksBacklinks.mockResolvedValue([]);
    linksUnlinked.mockResolvedValue([]);
    render(<Backlinks noteId="notes/target" title="Target" />);
    expect(await screen.findByText("No notes link here yet.")).toBeInTheDocument();
    expect(within(screen.getByRole("region", { name: "Backlinks" })).getByText("No plain-text mentions of this note.")).toBeInTheDocument();
  });
});

describe("buildRows", () => {
  it("emits sections, source headings and rows in order", () => {
    const rows = buildRows(LINKED, UNLINKED).map((r) => r.type);
    expect(rows).toEqual(["section", "source", "linked", "linked", "source", "linked", "section", "source", "unlinked"]);
  });
});
