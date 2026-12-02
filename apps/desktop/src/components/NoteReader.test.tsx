import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

const notes = vi.hoisted(() => ({ noteLocate: vi.fn() }));
vi.mock("../ipc/notes", () => notes);

import { usePanes } from "../stores/panes";
import { useUi } from "../stores/ui";
import NoteReader from "./NoteReader";

describe("NoteReader", () => {
  it("renders the note without frontmatter, with local images, tables and clickable links", async () => {
    const openNote = vi.spyOn(usePanes.getState(), "openNote").mockResolvedValue(undefined);
    notes.noteLocate.mockResolvedValue({ workspace: null, id: "notes/other" });
    const text = "---\ntags: [x]\n---\n# DFD\n\n![Level 0](diagrams/dfd0.png)\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\nSee [[Other note]].\n";
    render(<NoteReader leafId="p1" note={{ id: "P2/DFD/readme", title: "DFD", path: "P2/DFD/readme.md", text, mtime: 0 } as never} />);
    expect(await screen.findByRole("heading", { name: "DFD" })).toBeInTheDocument();
    expect(screen.queryByText(/tags:/)).not.toBeInTheDocument();
    expect(screen.getByRole("img", { name: "Level 0" })).toHaveAttribute("src", "wsfile://localhost/P2%2FDFD%2Fdiagrams%2Fdfd0.png");
    expect(screen.getByRole("table")).toHaveTextContent("AB12");
    fireEvent.click(screen.getByRole("button", { name: "Other note" }));
    await waitFor(() => expect(openNote).toHaveBeenCalledWith("notes/other", undefined));
    fireEvent.doubleClick(screen.getByRole("table"));
    expect(useUi.getState().reading.p1).toBe(true);
  });
});
