import { describe, expect, it } from "vitest";
import type { WorkspaceSummary } from "../../bindings/WorkspaceSummary";
import { subjectOf, switcherSections } from "./subjects";

const ws = (name: string, subject: string | null, over: Partial<WorkspaceSummary> = {}): WorkspaceSummary => ({
  id: name.toLowerCase().replace(/\W+/g, "-"), name, kind: subject ? "course" : "general", subject, root: `/lib/${name}`, lastOpened: 0, available: true, ...over,
});
const subjects = [
  { name: "Algebra", color: "#111111" },
  { name: "Physics", color: "#222222" },
  { name: "French", color: "#333333" },
];
const groups = [{ path: "University", subjects: ["Physics", "Algebra"] }];

describe("workspace switcher sections", () => {
  it("groups subject workspaces like the catalog and keeps the others apart", () => {
    const recents = [ws("Thesis", null), ws("French", "french"), ws("Algebra", "Algebra"), ws("Physics", "Physics"), ws("Gone", "Physics", { available: false })];
    const sections = switcherSections(recents, subjects, groups);
    expect(sections.map((s) => [s.label, s.items.map((i) => [i.workspace.name, i.color])])).toEqual([
      ["University", [["Algebra", "#111111"], ["Physics", "#222222"]]],
      ["No group", [["French", "#333333"]]],
      ["Other workspaces", [["Thesis", null]]],
    ]);
  });

  it("treats links to removed subjects as plain workspaces", () => {
    const sections = switcherSections([ws("Chemistry", "Chemistry"), ws("Algebra", "Algebra")], subjects, []);
    expect(sections.map((s) => [s.label, s.items.map((i) => i.workspace.name)])).toEqual([
      ["Subjects", ["Algebra"]],
      ["Other workspaces", ["Chemistry"]],
    ]);
    expect(subjectOf(ws("x", "PHYSICS"), subjects)?.color).toBe("#222222");
    expect(subjectOf(ws("x", null), subjects)).toBeNull();
  });

  it("has a single unlabeled section without subjects", () => {
    expect(switcherSections([ws("Thesis", null)], [], []).map((s) => s.label)).toEqual([null]);
  });
});
