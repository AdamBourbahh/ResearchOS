import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SubjectCatalog } from "../../bindings/SubjectCatalog";

const ipc = vi.hoisted(() => ({ plannerCatalog: vi.fn(), plannerCatalogSave: vi.fn(), plannerSubjectsSave: vi.fn() }));
vi.mock("../../ipc/planner", () => ipc);

import { useSubjects } from "../../stores/subjects";
import SubjectsPane from "./SubjectsPane";

/** The Rust side adds missing parent groups and sorts by path; the mock does the same. */
function normalize(c: SubjectCatalog): SubjectCatalog {
  const paths = new Set<string>();
  for (const g of c.groups) g.path.split("/").forEach((_, i, parts) => paths.add(parts.slice(0, i + 1).join("/")));
  const groups = [...paths].sort().map((path) => ({ path, subjects: c.groups.find((g) => g.path === path)?.subjects ?? [] }));
  return { subjects: c.subjects, groups };
}

let saved: SubjectCatalog[] = [];

describe("SubjectsPane", () => {
  beforeEach(() => {
    Object.values(ipc).forEach((f) => f.mockReset());
    saved = [];
    useSubjects.getState().reset();
    ipc.plannerCatalog.mockResolvedValue({ subjects: [{ name: "DDSI", color: "#9a8cff" }], groups: [] });
    ipc.plannerCatalogSave.mockImplementation(async (c: SubjectCatalog) => {
      const n = normalize(c);
      saved.push(n);
      return n;
    });
  });

  it("builds nested groups and adds a subject straight into the selected group", async () => {
    const user = userEvent.setup();
    render(<SubjectsPane />);
    const nav = await screen.findByRole("navigation", { name: "Subject groups" });
    await user.click(within(nav).getByRole("button", { name: /Group/ }));
    await user.type(screen.getByLabelText("New group"), "University{Enter}");
    await waitFor(() => expect(saved.at(-1)?.groups.map((g) => g.path)).toEqual(["University"]));
    expect(await screen.findByRole("heading", { name: "University" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /Group inside/ }));
    await user.type(screen.getByLabelText("New group inside University"), "2nd year{Enter}");
    await waitFor(() => expect(saved.at(-1)?.groups.map((g) => g.path)).toEqual(["University", "University/2nd year"]));
    expect(await screen.findByRole("heading", { name: "University › 2nd year" })).toBeInTheDocument();

    await user.type(screen.getByLabelText("New subject name"), "Algebra II{Enter}");
    await waitFor(() => expect(saved.at(-1)).toEqual({
      subjects: [{ name: "DDSI", color: "#9a8cff" }, { name: "Algebra II", color: "#5db5e8" }],
      groups: [{ path: "University", subjects: [] }, { path: "University/2nd year", subjects: ["Algebra II"] }],
    }));
    expect(within(nav).getByRole("button", { name: /^University1$/ })).toBeInTheDocument();
  });

  it("moves subjects between groups, recolours them and deletes a group into its parent", async () => {
    const user = userEvent.setup();
    ipc.plannerCatalog.mockResolvedValue({
      subjects: [{ name: "DDSI", color: "#9a8cff" }, { name: "English", color: "#61c79b" }],
      groups: [{ path: "Languages", subjects: ["English"] }, { path: "University", subjects: [] }, { path: "University/3rd year", subjects: ["DDSI"] }],
    });
    render(<SubjectsPane />);
    const ddsi = await screen.findByRole("combobox", { name: "Group of DDSI" });
    expect(ddsi).toHaveValue("University/3rd year");
    fireEvent.change(ddsi, { target: { value: "Languages" } });
    await waitFor(() => expect(saved.at(-1)?.groups.find((g) => g.path === "Languages")?.subjects).toEqual(["English", "DDSI"]));

    await user.click(within(screen.getByRole("radiogroup", { name: "Colour of English" })).getAllByRole("radio")[5]!);
    await waitFor(() => expect(saved.at(-1)?.subjects.find((s) => s.name === "English")?.color).toBe("#f0706d"));

    await user.click(within(screen.getByRole("navigation", { name: "Subject groups" })).getByRole("button", { name: /^Languages/ }));
    await user.click(screen.getByRole("button", { name: /Delete/ }));
    expect(screen.getByText(/its 2 subjects will move to no group/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Delete group" }));
    await waitFor(() => expect(saved.at(-1)?.groups.map((g) => g.path)).toEqual(["University", "University/3rd year"]));
    expect(saved.at(-1)?.groups.every((g) => !g.subjects.includes("English"))).toBe(true);
  });
});
