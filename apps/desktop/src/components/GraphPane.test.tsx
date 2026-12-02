import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { GraphData } from "../bindings/GraphData";

const graphQuery = vi.hoisted(() => vi.fn());
vi.mock("../ipc/graph", () => ({ graphQuery }));
vi.stubGlobal(
  "ResizeObserver",
  class {
    observe() {}
    disconnect() {}
  },
);

import { leaves } from "../lib/paneTree";
import { usePanes } from "../stores/panes";
import { useSubjects } from "../stores/subjects";
import { useWorkspace } from "../stores/workspace";
import GraphPane from "./GraphPane";

const node = (id: string, workspace: string | null) => ({ id, title: id, kind: "note" as const, x: 0, y: 0, degree: 1, workspace });
const LIBRARY: GraphData = {
  nodes: [node("notes/vectors", null), node("notes/waves", "physics-1")],
  edges: [{ source: 0, target: 1, kind: "wikilink" }],
  truncated: false,
};

function graphLeaf(): string {
  usePanes.getState().showGraph({ type: "global" });
  const leaf = leaves(usePanes.getState().root).find((l) => l.content?.kind === "graph");
  return leaf!.id;
}

function Current({ leafId }: { leafId: string }) {
  const leaf = usePanes((s) => leaves(s.root).find((l) => l.id === leafId));
  return leaf?.content?.kind === "graph" ? <GraphPane leafId={leafId} scope={leaf.content.scope} /> : null;
}

describe("GraphPane scope", () => {
  beforeEach(() => {
    usePanes.getState().reset();
    graphQuery.mockReset().mockImplementation(async (scope: { type: string }) =>
      scope.type === "library" ? LIBRARY : { nodes: [node("notes/vectors", null)], edges: [], truncated: false },
    );
    useWorkspace.setState({
      recents: [{ id: "physics-1", name: "Physics", kind: "course", subject: "Physics", root: "/lib/Physics", lastOpened: 0, available: true }],
      current: null,
    });
    useSubjects.setState({ subjects: [{ name: "Physics", color: "#5db5e8" }], groups: [], loaded: true });
  });

  it("shows the open workspace by default and switches to the whole library on demand", async () => {
    const user = userEvent.setup();
    const leafId = graphLeaf();
    render(<Current leafId={leafId} />);
    await waitFor(() => expect(graphQuery).toHaveBeenCalledWith({ type: "global" }));
    expect(screen.getByRole("radio", { name: "This workspace" })).toHaveAttribute("aria-checked", "true");
    expect(screen.queryByRole("list", { name: "Workspaces in the graph" })).toBeNull();

    await user.click(screen.getByRole("radio", { name: "Whole library" }));
    await waitFor(() => expect(graphQuery).toHaveBeenLastCalledWith({ type: "library" }));
    expect(screen.getByRole("img", { name: "Library knowledge graph" })).toBeInTheDocument();
    expect(await screen.findByRole("list", { name: "Workspaces in the graph" })).toHaveTextContent("Physics");

    await user.click(screen.getByRole("radio", { name: "This workspace" }));
    await waitFor(() => expect(graphQuery).toHaveBeenLastCalledWith({ type: "global" }));
  });

  it("local graphs have no scope switch", async () => {
    render(<GraphPane leafId="x" scope={{ type: "local", note: "notes/vectors", depth: 1 }} />);
    await waitFor(() => expect(graphQuery).toHaveBeenCalled());
    expect(screen.queryByRole("radiogroup", { name: "Graph scope" })).toBeNull();
  });
});
