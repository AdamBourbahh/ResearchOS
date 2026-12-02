import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ImportReport } from "../../bindings/ImportReport";

const ipc = vi.hoisted(() => ({ pickLockedInJson: vi.fn(), plannerImportLockedin: vi.fn(), plannerSubjects: vi.fn(), plannerCatalog: vi.fn(), plannerCatalogSave: vi.fn() }));
vi.mock("../../ipc/planner", () => ipc);

import { onPlannerChange } from "../../lib/planner/sync";
import { useToasts } from "../../stores/toast";
import { ImportLockedIn } from "./ImportLockedIn";

const report = (o: Partial<ImportReport> = {}): ImportReport => ({ dryRun: true, subjects: 4, tasks: 12, checklistItems: 30, blocks: 9, grades: 6, sessions: 20, skipped: ["task 'Old' already present"], ...o });

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.plannerSubjects.mockResolvedValue([]);
  ipc.plannerCatalog.mockResolvedValue({ subjects: [], groups: [] });
  useToasts.setState({ toasts: [] });
});

describe("Locked-In import", () => {
  it("previews with a dry run and writes nothing until confirmed", async () => {
    ipc.pickLockedInJson.mockResolvedValue("C:\\export.json");
    ipc.plannerImportLockedin.mockResolvedValueOnce(report()).mockResolvedValueOnce(report({ dryRun: false }));
    const changed = vi.fn();
    const off = onPlannerChange(changed);
    render(<ImportLockedIn />);
    fireEvent.click(screen.getByRole("button", { name: /Choose Locked-In export/ }));
    const preview = await screen.findByLabelText("Import preview");
    expect(ipc.plannerImportLockedin).toHaveBeenCalledTimes(1);
    expect(ipc.plannerImportLockedin).toHaveBeenCalledWith(null, "C:\\export.json", true);
    expect(preview).toHaveTextContent("Tasks12");
    expect(preview).toHaveTextContent("Schedule blocks9");
    expect(preview).toHaveTextContent("1 skipped");
    expect(changed).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Import now" }));
    await screen.findByLabelText("Import result");
    expect(ipc.plannerImportLockedin).toHaveBeenLastCalledWith(null, "C:\\export.json", false);
    expect(ipc.plannerImportLockedin).toHaveBeenCalledTimes(2);
    expect(changed).toHaveBeenCalledTimes(1);
    expect(useToasts.getState().toasts[0]?.message).toContain("12 tasks");
    expect(screen.queryByRole("button", { name: "Import now" })).toBeNull();
    off();
  });

  it("cancel discards the preview without importing", async () => {
    ipc.pickLockedInJson.mockResolvedValue("a.json");
    ipc.plannerImportLockedin.mockResolvedValue(report());
    render(<ImportLockedIn />);
    fireEvent.click(screen.getByRole("button", { name: /Choose Locked-In export/ }));
    await screen.findByLabelText("Import preview");
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByLabelText("Import preview")).toBeNull();
    expect(ipc.plannerImportLockedin).toHaveBeenCalledTimes(1);
  });

  it("does nothing when the picker is cancelled, disables import when everything exists already", async () => {
    ipc.pickLockedInJson.mockResolvedValueOnce(null);
    render(<ImportLockedIn />);
    fireEvent.click(screen.getByRole("button", { name: /Choose Locked-In export/ }));
    await waitFor(() => expect(ipc.pickLockedInJson).toHaveBeenCalled());
    expect(ipc.plannerImportLockedin).not.toHaveBeenCalled();
    ipc.pickLockedInJson.mockResolvedValueOnce("b.json");
    ipc.plannerImportLockedin.mockResolvedValue(report({ subjects: 0, tasks: 0, checklistItems: 0, blocks: 0, grades: 0, sessions: 0 }));
    fireEvent.click(screen.getByRole("button", { name: /Choose Locked-In export/ }));
    expect(await screen.findByRole("button", { name: "Import now" })).toBeDisabled();
    expect(screen.getByText("Nothing new to import.")).toBeInTheDocument();
  });

  it("shows the Rust error for a bad file and returns to the start", async () => {
    ipc.pickLockedInJson.mockResolvedValue("bad.json");
    ipc.plannerImportLockedin.mockRejectedValue({ code: "parse", message: "Not a Locked-In export" });
    render(<ImportLockedIn />);
    fireEvent.click(screen.getByRole("button", { name: /Choose Locked-In export/ }));
    await waitFor(() => expect(useToasts.getState().toasts[0]?.message).toBe("Not a Locked-In export"));
    expect(screen.queryByLabelText("Import preview")).toBeNull();
  });
});
