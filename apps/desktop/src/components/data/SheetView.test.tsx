import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SheetFile } from "../../bindings/SheetFile";
import { SheetView } from "./SheetView";

const ipc = vi.hoisted(() => ({ openSheet: vi.fn(), sheetPage: vi.fn(), saveSheet: vi.fn(), sheetChart: vi.fn(), exportSheetParquet: vi.fn() }));
vi.mock("../../ipc/data", () => ipc);
vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: ({ count }: { count: number }) => ({
    getTotalSize: () => count * 35,
    getVirtualItems: () => Array.from({ length: count }, (_, index) => ({ index, start: index * 35, size: 35 })),
  }),
}));

const file: SheetFile = { path: "experiments/measurements.csv", revision: "v1", headers: ["Quantity", "Price", "Total"], rowCount: 80 };
/**
 * Page requests are debounced by 120 ms. React commits state set by a resolved promise only when the
 * surrounding act() exits, so each round commits what the previous one resolved and then runs the new
 * debounce timer: open -> commit file -> timer -> page request -> commit rows.
 */
async function settle() {
  for (let round = 0; round < 3; round++) await act(async () => { await vi.advanceTimersByTimeAsync(150); });
}

describe("CSV workbench", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.resetAllMocks();
    ipc.openSheet.mockResolvedValue(file);
    ipc.sheetPage.mockImplementation(({ offset, revision, order }) => Promise.resolve({
      total: order.filter ? 1 : 80,
      rows: [{ row: offset, values: [revision === "v2" ? "6" : "3", "7", "=A2*B2"], computed: [null, null, revision === "v2" ? "42" : "21"] }],
    }));
    ipc.saveSheet.mockResolvedValue({ ...file, revision: "v2" });
  });

  afterEach(() => { vi.useRealTimers(); });

  it("exports the open table as Parquet next to it", async () => {
    ipc.exportSheetParquet.mockResolvedValue("experiments/measurements.parquet");
    render(<SheetView />);
    fireEvent.click(screen.getByRole("button", { name: "Open CSV or Parquet…" }));
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Export Parquet" }));
    await settle();
    expect(ipc.exportSheetParquet).toHaveBeenCalledWith(file);
    expect(screen.getByRole("status")).toHaveTextContent("Parquet saved to experiments/measurements.parquet.");
  });

  it("uses the source row number, preserves the raw formula and refreshes after saving", async () => {
    render(<SheetView />);
    fireEvent.click(screen.getByRole("button", { name: "Open CSV or Parquet…" }));
    await settle();
    const formula = screen.getByRole("button", { name: "Edit cell C2" });
    expect(formula).toHaveTextContent("21");
    expect(formula).toHaveAttribute("title", "=A2*B2");
    fireEvent.click(screen.getByRole("button", { name: "Edit cell A2" }));
    fireEvent.change(screen.getByRole("textbox", { name: "CSV cell value" }), { target: { value: "6" } });
    fireEvent.click(screen.getByRole("button", { name: "Apply cell" }));
    expect(screen.getByRole("button", { name: "Edit cell A2" })).toHaveTextContent("6");
    fireEvent.click(screen.getByRole("button", { name: "Save changes (1)" }));
    await settle();
    expect(ipc.saveSheet).toHaveBeenCalledWith(file, [{ row: 0, column: 0, value: "6" }]);
    expect(screen.getByRole("button", { name: "Edit cell C2" })).toHaveTextContent("42");
  });

  it("advances using the actual page length and resets the offset when filtering", async () => {
    render(<SheetView />);
    fireEvent.click(screen.getByRole("button", { name: "Open CSV or Parquet…" }));
    await settle();
    expect(screen.getByRole("button", { name: "Edit cell A2" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    await settle();
    expect(ipc.sheetPage).toHaveBeenLastCalledWith(expect.objectContaining({ offset: 1 }));
    fireEvent.change(screen.getByRole("textbox", { name: "Filter CSV rows" }), { target: { value: "sample" } });
    await settle();
    expect(ipc.sheetPage).toHaveBeenLastCalledWith(expect.objectContaining({
      offset: 0, order: expect.objectContaining({ filter: "sample" }),
    }));
  });
});
