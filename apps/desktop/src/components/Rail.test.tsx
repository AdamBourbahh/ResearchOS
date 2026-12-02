import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../ipc/planner", () => ({}));
vi.mock("../ipc/notes", () => ({ noteRead: vi.fn(), notesList: vi.fn() }));
vi.mock("../ipc/workspace", () => ({ workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(), workspaceCreate: vi.fn(), workspaceOpen: vi.fn(), workspaceForget: vi.fn(), pickFolder: vi.fn(), commandsRegister: vi.fn(), appReady: vi.fn() }));

import { NAV_ITEMS } from "../lib/planner/nav";
import { leaves } from "../lib/paneTree";
import { useInbox } from "../stores/inbox";
import { usePanes } from "../stores/panes";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { ShortcutHelp } from "./ShortcutHelp";
import { Rail } from "./Rail";

const focusedKind = () => {
  const s = usePanes.getState();
  return leaves(s.root).find((l) => l.id === s.focusedId)?.content?.kind;
};

beforeEach(() => {
  usePanes.getState().reset();
  useWorkspace.setState({ current: { id: "w1" } as never });
  useUi.setState({ railExpanded: true, shortcutsOpen: false, sidebarOpen: false });
});

describe("navigation rail", () => {
  it("lists every area, Files and Inbox included, in the planned order", () => {
    render(<Rail />);
    const labels = within(screen.getByRole("navigation", { name: "Primary" })).getAllByRole("button").map((b) => b.getAttribute("data-nav")).filter(Boolean);
    expect(labels).toEqual(["today", "tasks", "schedule", "focus", "subjects", "grades", "notes", "library", "lab", "study", "data", "graph", "files", "inbox", "agents", "cli", "settings"]);
    expect(NAV_ITEMS.map((i) => i.id)).toEqual(labels);
  });

  it("opens Files and Inbox panes from the rail", () => {
    render(<Rail />);
    fireEvent.click(screen.getByTestId("nav-files"));
    expect(focusedKind()).toBe("files");
    expect(screen.getByTestId("nav-files")).toHaveAttribute("aria-current", "page");
    fireEvent.click(screen.getByTestId("nav-inbox"));
    expect(focusedKind()).toBe("inbox");
  });

  it("shows the number of Inbox items waiting, capped at 99+", () => {
    useInbox.setState({ items: [] });
    const { rerender } = render(<Rail />);
    expect(screen.queryByTestId("nav-inbox-badge")).toBeNull();
    act(() => useInbox.setState({ items: Array.from({ length: 3 }, (_, i) => ({ path: `i${i}`, name: `i${i}`, kind: "text", source: "text", added: 0, tags: [], summary: null })) }));
    expect(screen.getByTestId("nav-inbox-badge")).toHaveTextContent("3");
    expect(screen.getByTestId("nav-inbox")).toHaveTextContent("Inbox");
    act(() => useInbox.setState({ items: Array.from({ length: 120 }, (_, i) => ({ path: `i${i}`, name: `i${i}`, kind: "text", source: "text", added: 0, tags: [], summary: null })) }));
    expect(screen.getByTestId("nav-inbox-badge")).toHaveTextContent("99+");
    act(() => useUi.setState({ railExpanded: false }));
    rerender(<Rail />);
    expect(screen.getByRole("button", { name: "Inbox (120 waiting)" })).toBeInTheDocument();
    useInbox.setState({ items: [] });
  });

  it("opens each planner area in a pane and marks it current", () => {
    render(<Rail />);
    for (const [label, kind] of [["Tasks", "tasks"], ["Schedule", "schedule"], ["Focus", "focus"], ["Grades", "grades"], ["Subjects", "subjects"], ["Settings", "settings"], ["Today", "today"]] as const) {
      fireEvent.click(screen.getByRole("button", { name: new RegExp(`^${label}`) }));
      expect(focusedKind()).toBe(kind);
      expect(screen.getByRole("button", { name: new RegExp(`^${label}`) })).toHaveAttribute("aria-current", "page");
    }
  });

  it("focuses an existing pane of that kind instead of opening a second one", () => {
    render(<Rail />);
    fireEvent.click(screen.getByRole("button", { name: /^Tasks/ }));
    fireEvent.click(screen.getByRole("button", { name: /^Schedule/ }));
    const before = leaves(usePanes.getState().root).length;
    fireEvent.click(screen.getByRole("button", { name: /^Tasks/ }));
    expect(leaves(usePanes.getState().root)).toHaveLength(before);
    expect(focusedKind()).toBe("tasks");
  });

  it("collapses to icons that keep an accessible name, and expands again", () => {
    render(<Rail />);
    fireEvent.click(screen.getByRole("button", { name: "Collapse navigation" }));
    expect(useUi.getState().railExpanded).toBe(false);
    expect(screen.getByRole("button", { name: "Tasks" })).toBeInTheDocument();
    expect(screen.queryByText("g t")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Expand navigation" }));
    expect(useUi.getState().railExpanded).toBe(true);
  });

  it("moves between entries with the arrow keys", () => {
    render(<Rail />);
    const today = document.querySelector<HTMLElement>('[data-nav="today"]')!;
    today.focus();
    fireEvent.keyDown(today, { key: "ArrowDown" });
    expect(document.activeElement).toBe(document.querySelector('[data-nav="tasks"]'));
    fireEvent.keyDown(document.activeElement!, { key: "ArrowUp" });
    fireEvent.keyDown(document.activeElement!, { key: "ArrowUp" });
    expect(document.activeElement).toBe(document.querySelector('[data-nav="settings"]'));
  });

  it("the Notes entry shows the notes sidebar", () => {
    render(<Rail />);
    fireEvent.click(screen.getByRole("button", { name: /^Notes/ }));
    expect(useUi.getState().sidebarOpen).toBe(true);
  });

  it("the help overlay lists the chords and closes on Escape", () => {
    render(<><Rail /><ShortcutHelp /></>);
    fireEvent.click(screen.getByRole("button", { name: "Keyboard shortcuts" }));
    const dialog = screen.getByRole("dialog", { name: "Keyboard shortcuts" });
    expect(within(dialog).getAllByRole("listitem").length).toBeGreaterThan(NAV_ITEMS.length);
    expect(within(dialog).getByText("Tasks").parentElement).toHaveTextContent("gt");
    fireEvent.keyDown(dialog, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
