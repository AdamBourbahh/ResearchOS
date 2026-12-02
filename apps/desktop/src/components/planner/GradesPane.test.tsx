import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { GradeSummary } from "../../bindings/GradeSummary";

const ipc = vi.hoisted(() => ({ plannerGrades: vi.fn(), plannerGradeSummaries: vi.fn(), plannerGradeUpsert: vi.fn(), plannerGradeDelete: vi.fn(), plannerSubjects: vi.fn(), plannerCatalog: vi.fn(), plannerCatalogSave: vi.fn(), plannerSubjectsSave: vi.fn() }));
vi.mock("../../ipc/planner", () => ipc);

import { useGrades } from "../../stores/grades";
import { useSubjects } from "../../stores/subjects";
import { useToasts } from "../../stores/toast";
import { usePanes } from "../../stores/panes";
import GradesPane from "./GradesPane";

const summary = (o: Partial<GradeSummary> = {}): GradeSummary => ({
  subject: "Maths", average: 7.5, theory: 7, practice: 8.25, gradedWeight: 60, secured: 4.5,
  needed: [
    { target: 5, status: "passed", needed: null },
    { target: 7, status: "achievable", needed: 7.75 },
    { target: 9, status: "impossible", needed: null },
  ], ...o,
});
const grade = { id: "g1", subject: "Maths", title: "Midterm", component: "theory" as const, score: 7.5, max: 10, weight: 30, date: "2025-02-10", notes: null };

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.plannerGrades.mockResolvedValue([grade]);
  ipc.plannerGradeSummaries.mockResolvedValue([summary(), summary({ subject: "History", average: null, theory: null, practice: null, gradedWeight: 0, secured: 0, needed: [] })]);
  ipc.plannerSubjects.mockResolvedValue([{ name: "Maths", color: "#9a8cff" }, { name: "History", color: "#5db5e8" }]);
  ipc.plannerCatalog.mockResolvedValue({ subjects: [{ name: "Maths", color: "#9a8cff" }, { name: "History", color: "#5db5e8" }], groups: [] });
  ipc.plannerGradeUpsert.mockResolvedValue(grade);
  useToasts.setState({ toasts: [] });
  useGrades.setState({ grades: [], summaries: [], custom: null, selected: null, loading: false });
  useSubjects.setState({ subjects: [], loaded: false });
});

describe("grades", () => {
  it("shows the weighted summary, theory/practice, secured and needed grades with status chips", async () => {
    render(<GradesPane />);
    const sum = await screen.findByLabelText("Summary");
    expect(within(sum).getByText("Average").nextSibling).toHaveTextContent("7.50");
    expect(within(sum).getByText("Theory").nextSibling).toHaveTextContent("7.00");
    expect(within(sum).getByText("Practice").nextSibling).toHaveTextContent("8.25");
    expect(within(sum).getByText("Secured").nextSibling).toHaveTextContent("4.50");
    expect(within(sum).getByText("Graded weight").nextSibling).toHaveTextContent("60%");
    expect(ipc.plannerGradeSummaries).toHaveBeenCalledWith(null, [5, 7, 9]);
    const needed = screen.getByLabelText("Needed grade");
    const row = (t: number) => needed.querySelector(`[data-target="${t}"]`) as HTMLElement;
    expect(row(5)).toHaveTextContent("Already passed");
    expect(row(7)).toHaveTextContent("Achievable");
    expect(row(7)).toHaveTextContent("Average 7.75 on the remaining weight");
    expect(row(9)).toHaveTextContent("Out of reach");
    expect(screen.getByRole("row", { name: /Midterm/ })).toHaveTextContent("7.50/10");
  });

  it("lists subjects with their averages and shows a dash when nothing is graded", async () => {
    render(<GradesPane />);
    const nav = await screen.findByRole("navigation", { name: "Subjects" });
    expect(within(nav).getByRole("button", { name: /Maths/ })).toHaveTextContent("7.50");
    fireEvent.click(within(nav).getByRole("button", { name: /History/ }));
    expect(within(nav).getByRole("button", { name: /History/ })).toHaveTextContent("\u2013");
    expect(screen.getByText("No grades for History yet.")).toBeInTheDocument();
  });

  it("recomputes with a custom target and rejects values outside 0-10", async () => {
    render(<GradesPane />);
    const box = await screen.findByLabelText("Custom target grade");
    ipc.plannerGradeSummaries.mockResolvedValue([summary({ needed: [...summary().needed, { target: 8.5, status: "achievable", needed: 9.1 }] })]);
    fireEvent.change(box, { target: { value: "8,5" } });
    await waitFor(() => expect(ipc.plannerGradeSummaries).toHaveBeenLastCalledWith(null, [5, 7, 9, 8.5]));
    expect(await screen.findByText("Average 9.10 on the remaining weight")).toBeInTheDocument();
    fireEvent.change(box, { target: { value: "11" } });
    expect(screen.getByRole("alert")).toHaveTextContent("0 to 10");
    expect(ipc.plannerGradeSummaries).toHaveBeenCalledTimes(2);
  });

  it("validates and saves a grade for the selected subject", async () => {
    render(<GradesPane />);
    fireEvent.click(await screen.findByRole("button", { name: "Add grade" }));
    const form = screen.getByRole("form", { name: "New grade" });
    fireEvent.change(within(form).getByLabelText("Title"), { target: { value: "Quiz" } });
    fireEvent.change(within(form).getByLabelText("Score"), { target: { value: "12" } });
    fireEvent.change(within(form).getByLabelText("Weight (%)"), { target: { value: "10" } });
    fireEvent.click(within(form).getByRole("button", { name: "Add grade" }));
    expect(within(form).getByRole("alert")).toHaveTextContent("cannot exceed");
    expect(ipc.plannerGradeUpsert).not.toHaveBeenCalled();
    fireEvent.change(within(form).getByLabelText("Score"), { target: { value: "8" } });
    fireEvent.click(within(form).getByRole("button", { name: "Add grade" }));
    await waitFor(() => expect(ipc.plannerGradeUpsert).toHaveBeenCalledWith(null, { id: "", subject: "Maths", title: "Quiz", component: null, score: 8, max: 10, weight: 10, date: null, notes: null }));
  });

  it("sends you to the Subjects pane to add or group subjects", async () => {
    render(<GradesPane />);
    fireEvent.click(await screen.findByRole("button", { name: "Add or group subjects" }));
    const s = usePanes.getState();
    const kinds: string[] = [];
    const walk = (n: typeof s.root): void => (n.type === "leaf" ? void kinds.push(n.content?.kind ?? "") : (walk(n.a), walk(n.b)));
    walk(s.root);
    expect(kinds).toContain("subjects");
  });
});
