import { render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { LabChart } from "./LabChart";
import { labSeries } from "../../ipc/lab";
import { emitApp } from "../../lib/bus";
import type { SeriesRequest } from "../../bindings/SeriesRequest";
import type { Series } from "../../ipc/binary";
vi.mock("../../ipc/lab", () => ({ labSeries: vi.fn() }));
vi.mock("./plot", () => ({
  mountPlot: vi.fn(() => () => {}),
  PLOT_COLORS: ["accent"],
}));
const req: SeriesRequest = {
  runIds: ["a.csv"],
  metric: "loss",
  x: "step",
  smooth: 0,
  maxPoints: 10,
  band: "none",
  range: null,
};
const data: Series = {
  id: "a.csv",
  x: new Float32Array([0, 1]),
  y: new Float32Array([1, 2]),
  nSource: 100,
};
beforeEach(() => {
  vi.clearAllMocks();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});
it("discards stale replies when a different metric is selected", async () => {
  let resolve: (s: Series[]) => void = () => {};
  vi.mocked(labSeries)
    .mockImplementationOnce(
      () =>
        new Promise((r) => {
          resolve = r;
        }),
    )
    .mockResolvedValueOnce([{ ...data, id: "new" }]);
  const { rerender } = render(<LabChart request={req} />);
  rerender(<LabChart request={{ ...req, metric: "accuracy" }} />);
  expect(await screen.findByText(/new: 2 \/ 100 points/)).toBeInTheDocument();
  resolve([data]);
  await waitFor(() =>
    expect(screen.queryByText(/a.csv: 2/)).not.toBeInTheDocument(),
  );
});
it("refreshes a live run and shows backend errors", async () => {
  vi.mocked(labSeries)
    .mockResolvedValueOnce([data])
    .mockRejectedValueOnce({ code: "notFound", message: "Run was removed" });
  render(<LabChart request={req} />);
  expect(await screen.findByText(/a.csv: 2/)).toBeInTheDocument();
  emitApp({ type: "entity", entity: { type: "run", id: "a.csv" } });
  expect(await screen.findByRole("alert")).toHaveTextContent("Run was removed");
  expect(screen.queryByText(/a.csv: 2/)).not.toBeInTheDocument();
});
