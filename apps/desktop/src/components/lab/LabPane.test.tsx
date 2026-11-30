import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import LabPane from "./LabPane";
import {
  hypothesesList,
  hypothesisCreate,
  labDiff,
  labExportTable,
  labRun,
  labRuns,
} from "../../ipc/lab";
import type { ExperimentRun } from "../../bindings/ExperimentRun";
vi.mock("../../ipc/lab", () => ({
  labRuns: vi.fn(),
  labRun: vi.fn(),
  labDiff: vi.fn(),
  labExportTable: vi.fn(),
  hypothesesList: vi.fn(),
  hypothesisCreate: vi.fn(),
}));
vi.mock("./LabChart", () => ({
  LabChart: ({ request }: { request: { runIds: string[] } }) => (
    <div aria-label="Plot selection">{request.runIds.join(",")}</div>
  ),
}));
vi.mock("./HypothesisView", () => ({
  HypothesisView: ({ id }: { id: string }) => <div>Hypothesis detail {id}</div>,
}));
const run = (id: string): ExperimentRun => ({
  id,
  name: id,
  sourcePath: `experiments/${id}`,
  format: "csv",
  status: "completed",
  hyperparams: { lr: 0.01 },
  metrics: [{ name: "loss", nPoints: 20, min: 1, max: 4, last: 1 }],
  hardware: null,
  gitSha: "abc",
  hypothesis: null,
  startedAt: 1,
  endedAt: 20,
});
beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(labRuns).mockResolvedValue({
    runs: [run("a.csv"), run("b.csv")],
    total: 2,
  });
  vi.mocked(labRun).mockImplementation(async (id) => run(id));
  vi.mocked(labDiff).mockResolvedValue({
    left: "a.csv",
    right: "b.csv",
    changes: [{ field: "hyperparams.lr", left: "0.01", right: "0.02" }],
  });
  vi.mocked(labExportTable).mockResolvedValue(
    "\\begin{tabular}{lr}\nA & 1\\\\\n\\end{tabular}",
  );
  vi.mocked(hypothesesList).mockResolvedValue([]);
});
it("selects runs, compares them in Rust and exports a table", async () => {
  render(<LabPane tab="runs" selected={null} />);
  fireEvent.click(await screen.findByLabelText("Select a.csv"));
  fireEvent.click(screen.getByLabelText("Select b.csv"));
  expect(await screen.findByLabelText("Plot selection")).toHaveTextContent(
    "a.csv,b.csv",
  );
  expect(await screen.findByText("hyperparams.lr")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "Export LaTeX" }));
  expect(
    (
      await screen.findByRole<HTMLTextAreaElement>("textbox", {
        name: "LaTeX table",
      })
    ).value,
  ).toContain("tabular");
  expect(labExportTable).toHaveBeenCalledWith(["a.csv", "b.csv"], ["loss"]);
});
it("offers only x columns present in every selected run", async () => {
  const withTime = (id: string): ExperimentRun => ({
    ...run(id),
    metrics: [
      ...run(id).metrics,
      { name: "time", nPoints: 20, min: 0, max: 9, last: 9 },
    ],
  });
  vi.mocked(labRuns).mockResolvedValue({
    runs: [withTime("a.csv"), run("b.csv")],
    total: 2,
  });
  vi.mocked(labRun).mockImplementation(async (id) =>
    id === "a.csv" ? withTime(id) : run(id),
  );
  render(<LabPane tab="runs" selected={null} />);
  fireEvent.click(await screen.findByLabelText("Select a.csv"));
  await screen.findByLabelText("X axis");
  expect(
    Array.from(screen.getByLabelText("X axis").querySelectorAll("option")).map(
      (o) => o.textContent,
    ),
  ).toContain("time");
  fireEvent.click(screen.getByLabelText("Select b.csv"));
  await waitFor(() =>
    expect(
      Array.from(
        screen.getByLabelText("X axis").querySelectorAll("option"),
      ).map((o) => o.textContent),
    ).toEqual(["step", "loss"]),
  );
});
it("opens a selected run outside the current ledger page", async () => {
  render(<LabPane tab="runs" selected="outside.csv" />);
  expect(await screen.findByLabelText("Plot selection")).toHaveTextContent(
    "outside.csv",
  );
});
it("creates a file-backed hypothesis and shows it", async () => {
  vi.mocked(hypothesisCreate).mockResolvedValue({
    id: "H-01",
    statement: "Warmup helps",
    theoreticalBasis: "",
    variables: [],
    successCriteria: [],
    status: "proposed",
    papers: [],
    runs: [],
    created: 1,
    updated: 1,
  });
  render(<LabPane tab="hypotheses" selected={null} />);
  await waitFor(() => expect(hypothesesList).toHaveBeenCalled());
  fireEvent.change(screen.getByLabelText("Hypothesis statement"), {
    target: { value: "Warmup helps" },
  });
  fireEvent.click(screen.getByRole("button", { name: "New hypothesis" }));
  expect(await screen.findByText("Hypothesis detail H-01")).toBeInTheDocument();
  expect(hypothesisCreate).toHaveBeenCalledWith("Warmup helps");
});
