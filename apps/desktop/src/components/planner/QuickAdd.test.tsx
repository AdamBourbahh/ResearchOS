import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const ipc = vi.hoisted(() => ({ plannerQuickParse: vi.fn(), plannerQuickAdd: vi.fn(), plannerTaskSetStatus: vi.fn(), plannerSubjects: vi.fn(), plannerCatalog: vi.fn(), plannerCatalogSave: vi.fn() }));
vi.mock("../../ipc/planner", () => ipc);
vi.mock("../../ipc/search", () => ({ searchQuery: vi.fn().mockResolvedValue([]) }));
vi.mock("../../ipc/notes", () => ({ noteRead: vi.fn(), notesList: vi.fn() }));
vi.mock("../../ipc/workspace", () => ({ workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(), workspaceCreate: vi.fn(), workspaceOpen: vi.fn(), workspaceForget: vi.fn(), pickFolder: vi.fn(), commandsRegister: vi.fn(), appReady: vi.fn() }));

import { task } from "../../lib/planner/fixtures";
import { Palette } from "../Palette";
import { usePalette } from "../../stores/palette";
import { useToasts } from "../../stores/toast";
import { QuickAddBar } from "./QuickAdd";

const parsed = { title: "Practice 2", due: "2025-03-07", dueTime: "18:00", subject: "math", kind: "practice" as const };

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.plannerCatalog.mockResolvedValue({ subjects: [], groups: [] });
  ipc.plannerQuickParse.mockResolvedValue(parsed);
  ipc.plannerQuickAdd.mockResolvedValue(task({ title: "Practice 2", due: "2025-03-07" }));
  ipc.plannerTaskSetStatus.mockResolvedValue(task());
  useToasts.setState({ toasts: [] });
  usePalette.setState({ open: false, query: "", hits: [], selected: 0 });
});

describe("quick add", () => {
  it("shows what Rust parsed as chips while typing, then adds and offers Undo", async () => {
    render(<QuickAddBar />);
    const box = screen.getByLabelText("Quick add task");
    fireEvent.change(box, { target: { value: "Practice 2 fri 18:00 #math" } });
    const chips = await screen.findByLabelText("Parsed task");
    await waitFor(() => expect(chips).toHaveTextContent("Practice 2"));
    expect(chips).toHaveTextContent("Fri 7 Mar");
    expect(chips).toHaveTextContent("18:00");
    expect(chips).toHaveTextContent("practice");
    expect(chips).toHaveTextContent("math");
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() => expect(ipc.plannerQuickAdd).toHaveBeenCalledWith(null, "Practice 2 fri 18:00 #math"));
    await waitFor(() => expect((box as HTMLInputElement).value).toBe(""));
    const toast = useToasts.getState().toasts[0];
    expect(toast?.action?.label).toBe("Undo");
    toast?.action?.run();
    await waitFor(() => expect(ipc.plannerTaskSetStatus).toHaveBeenCalledWith("w1", "tasks/essay", "discarded"));
  });

  it("keeps the text when adding fails", async () => {
    ipc.plannerQuickAdd.mockRejectedValue({ code: "io", message: "disk full" });
    render(<QuickAddBar />);
    const box = screen.getByLabelText("Quick add task");
    fireEvent.change(box, { target: { value: "Buy ink" } });
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() => expect(useToasts.getState().toasts[0]?.message).toBe("disk full"));
    expect((box as HTMLInputElement).value).toBe("Buy ink");
  });
});

describe("palette + prefix", () => {
  it("turns into a quick-add line with a live preview and Enter adds the task", async () => {
    render(<Palette />);
    usePalette.getState().show();
    const input = await screen.findByRole("combobox");
    fireEvent.change(input, { target: { value: "+ Practice 2 fri" } });
    await waitFor(() => expect(ipc.plannerQuickParse).toHaveBeenCalledWith("Practice 2 fri"));
    expect(await screen.findByLabelText("Parsed task")).toHaveTextContent("Practice 2");
    expect(screen.queryByText(/results$/)).toBeNull();
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.plannerQuickAdd).toHaveBeenCalledWith(null, "Practice 2 fri"));
    await waitFor(() => expect(usePalette.getState().open).toBe(false));
  });

  it("opens pre-filled from the Quick add command", async () => {
    render(<Palette />);
    usePalette.getState().show("+ ");
    expect((await screen.findByRole("combobox") as HTMLInputElement).value).toBe("+ ");
    expect(screen.getByText("Try: Practice 2 fri 18:00 #math")).toBeInTheDocument();
  });
});
